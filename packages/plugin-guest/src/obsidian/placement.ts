import type { Element, HTMLElement } from "../dom/element"

/** The space between a popup and what it belongs to. */
const GAP = 4

/** Puts a popup under an element, or over it when there is more room, within the window. */
export function placeBeside(popup: HTMLElement, anchor: Element): void {
	const at = anchor.getBoundingClientRect()
	const { innerWidth: width, innerHeight: height } = globalThis as unknown as {
		innerWidth: number
		innerHeight: number
	}
	const below = height - at.bottom - GAP
	const above = at.top - GAP
	const isBelow = below >= above
	const isLeft = at.left <= width - at.right
	Object.assign(popup.style, {
		top: isBelow ? `${at.bottom + GAP}px` : "auto",
		bottom: isBelow ? "auto" : `${height - at.top + GAP}px`,
		left: isLeft ? `${at.left}px` : "auto",
		right: isLeft ? "auto" : `${width - at.right}px`,
		maxHeight: `${Math.max(isBelow ? below : above, 0)}px`,
	})
}
