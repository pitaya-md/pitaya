import { reportMissing } from "../missing"

export interface Rect {
	x: number
	y: number
	width: number
	height: number
}

export class DOMRect {
	constructor(
		public x = 0,
		public y = 0,
		public width = 0,
		public height = 0,
	) {}

	static fromRect(rect: Partial<Rect> = {}): DOMRect {
		return new DOMRect(rect.x, rect.y, rect.width, rect.height)
	}

	get top(): number {
		return Math.min(this.y, this.y + this.height)
	}

	get left(): number {
		return Math.min(this.x, this.x + this.width)
	}

	get right(): number {
		return Math.max(this.x, this.x + this.width)
	}

	get bottom(): number {
		return Math.max(this.y, this.y + this.height)
	}

	toJSON(): Record<string, number> {
		const { x, y, width, height, top, right, bottom, left } = this
		return { x, y, width, height, top, right, bottom, left }
	}
}

/** The box of an element with its sizes inside the border, inside the padding and with overflow. */
export interface LayoutBox extends Rect {
	clientWidth: number
	clientHeight: number
	contentWidth: number
	contentHeight: number
	scrollWidth: number
	scrollHeight: number
}

/** `null` for the whole when the host lays nothing out, and for a node that is not drawn. */
type Measure = (nodeIds: number[]) => (LayoutBox | null)[] | null

interface Measurable {
	$id: number
	$connected: boolean
}

let measure: Measure | null = null

export function setMeasure(next: Measure | null): void {
	measure = next
}

/** The boxes of those that are drawn, or `null` when nothing can be measured. */
export function measureNodes<Node extends Measurable>(nodes: Node[]): Map<Node, LayoutBox> | null {
	const connected = nodes.filter((node) => node.$connected)
	const boxes = connected.length > 0 ? measure?.(connected.map((node) => node.$id)) : []
	if (!boxes) {
		reportMissing("ResizeObserver and IntersectionObserver")
		return null
	}
	const measured = new Map<Node, LayoutBox>()
	connected.forEach((node, index) => {
		const box = boxes[index]
		if (box) measured.set(node, box)
	})
	return measured
}

/** A detached element has no box in a browser either. A connected one that cannot be measured is reported. */
export function measureBox(node: Measurable, api: string): LayoutBox | null {
	if (!node.$connected) return null
	const box = measure?.([node.$id])?.[0]
	if (!box) reportMissing(api)
	return box ?? null
}

export function measureNode(node: Measurable, api: string): DOMRect {
	return DOMRect.fromRect(measureBox(node, api) ?? {})
}
