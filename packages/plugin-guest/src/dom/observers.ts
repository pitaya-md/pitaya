import type { Node } from "./node"

export interface MutationRecord {
	type: "childList" | "attributes" | "characterData"
	target: Node
	addedNodes: Node[]
	removedNodes: Node[]
	previousSibling: Node | null
	nextSibling: Node | null
	attributeName: string | null
	attributeNamespace: string | null
	oldValue: string | null
}

interface ObserveOptions {
	childList?: boolean
	attributes?: boolean
	characterData?: boolean
	subtree?: boolean
	attributeOldValue?: boolean
	characterDataOldValue?: boolean
	attributeFilter?: string[]
}

type MutationCallback = (records: MutationRecord[], observer: MutationObserver) => void

const active = new Set<MutationObserver>()
let scheduled = false
let reportObserverError: (error: unknown) => void = () => {}

export function setObserverErrorReporter(report: (error: unknown) => void): void {
	reportObserverError = report
}

export function hasMutationObservers(): boolean {
	return active.size > 0
}

function deliver(): void {
	scheduled = false
	for (const observer of [...active]) {
		const records = observer.takeRecords()
		if (records.length === 0) continue
		try {
			observer.$callback.call(observer, records, observer)
		} catch (error) {
			reportObserverError(error)
		}
	}
}

export function queueMutation(
	change: Pick<MutationRecord, "type" | "target"> & Partial<MutationRecord>,
): void {
	const mutation: MutationRecord = {
		addedNodes: [],
		removedNodes: [],
		previousSibling: null,
		nextSibling: null,
		attributeName: null,
		attributeNamespace: null,
		oldValue: null,
		...change,
	}
	for (const observer of active) observer.$offer(mutation)
	if (scheduled) return
	scheduled = true
	queueMicrotask(deliver)
}

export class MutationObserver {
	readonly $callback: MutationCallback
	readonly $targets = new Map<Node, ObserveOptions>()
	$records: MutationRecord[] = []

	constructor(callback: MutationCallback) {
		if (typeof callback !== "function") throw new TypeError("MutationObserver needs a callback")
		this.$callback = callback
	}

	observe(target: Node, options: ObserveOptions = {}): void {
		const settings = { ...options }
		if (settings.attributes === undefined) {
			settings.attributes = Boolean(settings.attributeFilter || settings.attributeOldValue)
		}
		if (settings.characterData === undefined) {
			settings.characterData = Boolean(settings.characterDataOldValue)
		}
		if (!settings.childList && !settings.attributes && !settings.characterData) {
			throw new TypeError("MutationObserver.observe needs childList, attributes or characterData")
		}
		this.$targets.set(target, settings)
		active.add(this)
	}

	disconnect(): void {
		this.$targets.clear()
		this.$records = []
		active.delete(this)
	}

	takeRecords(): MutationRecord[] {
		const records = this.$records
		this.$records = []
		return records
	}

	$offer(mutation: MutationRecord): void {
		for (const [target, options] of this.$targets) {
			if (!options[mutation.type]) continue
			if (mutation.target !== target && !(options.subtree && target.contains(mutation.target))) {
				continue
			}
			if (
				options.attributeFilter &&
				mutation.attributeName !== null &&
				!options.attributeFilter.includes(mutation.attributeName)
			) {
				continue
			}
			this.$records.push(mutation)
			return
		}
	}
}
