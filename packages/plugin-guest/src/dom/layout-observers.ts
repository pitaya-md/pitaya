import type { Element } from "./element"
import { DOMRect, type LayoutBox, measureNodes } from "./layout"

interface Size {
	width: number
	height: number
}

type Watch = (isObserving: boolean) => void

const active = new Set<LayoutObserver>()
let scheduled = false
let watch: Watch = () => {}
let viewport: () => Size = () => ({ width: 0, height: 0 })
let reportObserverError: (error: unknown) => void = () => {}

/** `watch` tells the host whether to send a message after each layout. */
export function setLayoutObservation(
	next: Watch,
	readViewport: () => Size,
	report: (error: unknown) => void,
): void {
	watch = next
	viewport = readViewport
	reportObserverError = report
}

/** Tells the observers what is different since the last time. */
export function layoutChanged(): void {
	scheduled = false
	const nodes = new Set<Element>()
	for (const observer of active) for (const node of observer.$nodes()) nodes.add(node)
	if (nodes.size === 0) return
	const measured = measureNodes([...nodes])
	if (!measured) return
	for (const observer of [...active]) {
		try {
			observer.$compare(measured)
		} catch (error) {
			reportObserverError(error)
		}
	}
}

function schedule(): void {
	if (scheduled) return
	scheduled = true
	queueMicrotask(layoutChanged)
}

abstract class LayoutObserver<State = unknown> {
	/** What each target was the last time, or `null` before the first time. */
	readonly $targets = new Map<Element, State | null>()

	$observe(target: Element): void {
		this.$targets.set(target, null)
		if (active.size === 0) watch(true)
		active.add(this)
		schedule()
	}

	unobserve(target: Element): void {
		this.$targets.delete(target)
		if (this.$targets.size === 0) this.disconnect()
	}

	disconnect(): void {
		this.$targets.clear()
		if (active.delete(this) && active.size === 0) watch(false)
	}

	$nodes(): Element[] {
		return [...this.$targets.keys()]
	}

	abstract $compare(measured: Map<Element, LayoutBox>): void
}

type ResizeCallback = (entries: ResizeObserverEntry[], observer: ResizeObserver) => void

interface ResizeObserverSize {
	inlineSize: number
	blockSize: number
}

export class ResizeObserverEntry {
	readonly contentRect: DOMRect
	readonly contentBoxSize: ResizeObserverSize[]
	readonly borderBoxSize: ResizeObserverSize[]

	constructor(
		readonly target: Element,
		box: LayoutBox,
	) {
		this.contentRect = new DOMRect(0, 0, box.contentWidth, box.contentHeight)
		this.contentBoxSize = [{ inlineSize: box.contentWidth, blockSize: box.contentHeight }]
		this.borderBoxSize = [{ inlineSize: box.width, blockSize: box.height }]
	}
}

export class ResizeObserver extends LayoutObserver<string> {
	readonly $callback: ResizeCallback
	readonly $byBorder = new WeakSet<Element>()

	constructor(callback: ResizeCallback) {
		super()
		if (typeof callback !== "function") throw new TypeError("ResizeObserver needs a callback")
		this.$callback = callback
	}

	observe(target: Element, { box = "content-box" }: { box?: string } = {}): void {
		if (box === "border-box") this.$byBorder.add(target)
		else this.$byBorder.delete(target)
		this.$observe(target)
	}

	$compare(measured: Map<Element, LayoutBox>): void {
		const entries: ResizeObserverEntry[] = []
		for (const [target, before] of this.$targets) {
			const box = measured.get(target)
			if (!box) continue
			const size = this.$byBorder.has(target)
				? `${box.width} ${box.height}`
				: `${box.contentWidth} ${box.contentHeight}`
			if (size === before) continue
			this.$targets.set(target, size)
			entries.push(new ResizeObserverEntry(target, box))
		}
		if (entries.length > 0) this.$callback.call(this, entries, this)
	}
}

interface IntersectionOptions {
	root?: Element | null
	rootMargin?: string
	threshold?: number | number[]
}

type IntersectionCallback = (
	entries: IntersectionObserverEntry[],
	observer: IntersectionObserver,
) => void

export interface IntersectionObserverEntry {
	time: number
	target: Element
	isIntersecting: boolean
	intersectionRatio: number
	boundingClientRect: DOMRect
	intersectionRect: DOMRect
	rootBounds: DOMRect
}

/** Sides in the order of CSS, each in pixels or in percent of the root. */
function parseMargin(text: string): string[] {
	const [top = "0px", right = top, bottom = top, left = right] = text.trim().split(/\s+/)
	return [top, right, bottom, left]
}

function grow(root: DOMRect, margin: string[]): DOMRect {
	const [top = 0, right = 0, bottom = 0, left = 0] = margin.map((side, index) => {
		const length = Number.parseFloat(side) || 0
		return side.endsWith("%") ? (length / 100) * (index % 2 ? root.width : root.height) : length
	})
	return new DOMRect(
		root.x - left,
		root.y - top,
		root.width + left + right,
		root.height + top + bottom,
	)
}

function intersect(one: DOMRect, other: DOMRect): DOMRect | null {
	const left = Math.max(one.left, other.left)
	const top = Math.max(one.top, other.top)
	const right = Math.min(one.right, other.right)
	const bottom = Math.min(one.bottom, other.bottom)
	return right < left || bottom < top ? null : new DOMRect(left, top, right - left, bottom - top)
}

/** Without a root, what an element in between hides counts as visible. */
export class IntersectionObserver extends LayoutObserver<number> {
	readonly root: Element | null
	readonly rootMargin: string
	readonly thresholds: number[]
	readonly $callback: IntersectionCallback
	$records: IntersectionObserverEntry[] = []

	constructor(callback: IntersectionCallback, options: IntersectionOptions = {}) {
		super()
		if (typeof callback !== "function") {
			throw new TypeError("IntersectionObserver needs a callback")
		}
		const { root = null, rootMargin = "0px", threshold = 0 } = options
		this.$callback = callback
		this.root = root
		this.rootMargin = parseMargin(rootMargin).join(" ")
		this.thresholds = [threshold].flat().sort((one, other) => one - other)
	}

	observe(target: Element): void {
		this.$observe(target)
	}

	takeRecords(): IntersectionObserverEntry[] {
		return this.$records.splice(0)
	}

	override $nodes(): Element[] {
		return this.root?.nodeType === 1 ? [...super.$nodes(), this.root] : super.$nodes()
	}

	$compare(measured: Map<Element, LayoutBox>): void {
		const { width, height } = viewport()
		const box = this.root?.nodeType === 1 ? measured.get(this.root) : { x: 0, y: 0, width, height }
		if (!box) return
		const rootBounds = grow(DOMRect.fromRect(box), parseMargin(this.rootMargin))
		for (const [target, before] of this.$targets) {
			const own = measured.get(target)
			if (!own && before === null) continue
			const boundingClientRect = DOMRect.fromRect(own)
			const shared = own ? intersect(boundingClientRect, rootBounds) : null
			const area = boundingClientRect.width * boundingClientRect.height
			const intersectionRatio =
				shared === null ? 0 : area > 0 ? (shared.width * shared.height) / area : 1
			const passed = this.thresholds.filter((limit) => intersectionRatio >= limit).length
			const step = shared === null ? 0 : passed
			if (step === before) continue
			this.$targets.set(target, step)
			this.$records.push({
				time: performance.now(),
				target,
				isIntersecting: step > 0,
				intersectionRatio,
				boundingClientRect,
				intersectionRect: shared ?? new DOMRect(),
				rootBounds,
			})
		}
		const records = this.takeRecords()
		if (records.length > 0) this.$callback.call(this, records, this)
	}
}
