import type { SheetUser } from "./cssom"
import type { Node } from "./node"

export const Op = {
	Element: 1,
	Text: 2,
	Move: 3,
	Remove: 4,
	SetAttribute: 5,
	RemoveAttribute: 6,
	SetText: 7,
	SetValue: 8,
	SetChecked: 9,
	Listen: 10,
	Unlisten: 11,
	Focus: 12,
	ScrollTo: 13,
	ScrollIntoView: 14,
	SetSheet: 15,
	SetDragged: 16,
	SetSelection: 17,
} as const

interface StyledElement {
	readonly $id: number
	readonly $connected: boolean
	getAttribute(name: string): string | null
}

const connectedNodes = new Map<number, Node>()
let ops: (number | string)[] = []
let dirtyStyles = new Set<StyledElement>()
let dirtySheets = new Set<SheetUser>()
let nextNodeId = 1

export function connectNode(node: Node): number {
	const id = nextNodeId++
	connectedNodes.set(id, node)
	return id
}

export function disconnectNode(id: number): void {
	connectedNodes.delete(id)
}

export function findNode(id: number): Node | null {
	return connectedNodes.get(id) ?? null
}

export function record(...values: (number | string)[]): void {
	for (const value of values) ops.push(value)
}

/** Style writes come in bursts, so an element's `style` attribute is sent once per flush. */
export function markStyle(element: StyledElement): void {
	dirtyStyles.add(element)
}

/** The text of a sheet that a script changed is sent once per flush, after its element. */
export function markSheet(user: SheetUser): void {
	dirtySheets.add(user)
}

export function takeMutations(): (number | string)[] | null {
	if (dirtyStyles.size > 0) {
		for (const element of dirtyStyles) {
			if (!element.$connected) continue
			record(Op.SetAttribute, element.$id, "style", element.getAttribute("style") ?? "")
		}
		dirtyStyles = new Set()
	}
	if (dirtySheets.size > 0) {
		for (const user of dirtySheets) {
			const text = user.$sheetText()
			if (user.$connected && text !== null) record(Op.SetSheet, user.$id, text)
		}
		dirtySheets = new Set()
	}
	if (ops.length === 0) return null
	const batch = ops
	ops = []
	return batch
}
