import { type Element, SVG_NAMESPACE } from "../dom/element"
import { parseMarkup } from "../dom/markup"
import { getCurrentDocument } from "../dom/node"

const customIcons = new Map<string, string>()

export function addIcon(id: string, content: string): void {
	customIcons.set(id, content)
}

export function removeIcon(id: string): void {
	customIcons.delete(id)
}

/** Set once by the application, because icons are drawn before there is one. */
let readHostIcons: () => string[] = () => []
let hostIcons: Set<string> | null = null

export function setIconSource(read: () => string[]): void {
	readHostIcons = read
	hostIcons = null
}

function getHostIcons(): Set<string> {
	hostIcons ??= new Set(readHostIcons())
	return hostIcons
}

export function getIconIds(): string[] {
	return [...getHostIcons(), ...customIcons.keys()]
}

function createIcon(id: string): Element {
	const svg = getCurrentDocument().createElementNS(SVG_NAMESPACE, "svg")
	svg.setAttribute("class", `svg-icon ${id}`)
	svg.setAttribute("data-icon", id)
	svg.setAttribute("viewBox", "0 0 100 100")
	const content = customIcons.get(id)
	if (content) {
		const fragment = parseMarkup(`<svg>${content}</svg>`, null)
		for (const child of fragment.firstChild?.$children() ?? []) svg.appendChild(child)
	}
	return svg
}

export function getIcon(id: string): Element | null {
	const known = customIcons.has(id) || getHostIcons().has(id) || getHostIcons().has(`lucide-${id}`)
	return known ? createIcon(id) : null
}

/** Built-in icons are drawn by the host, which resolves the name in `data-icon`. */
export function setIcon(parent: Element, id: string): void {
	parent.replaceChildren(...(id ? [createIcon(id)] : []))
}

interface TooltipOptions {
	placement?: string
	classes?: string[]
	gap?: number
	delay?: number
}

export function setTooltip(element: Element, tooltip: string, options: TooltipOptions = {}): void {
	if (!tooltip) {
		element.removeAttribute("aria-label")
		return
	}
	element.setAttribute("aria-label", tooltip)
	if (options.placement) element.setAttribute("data-tooltip-position", options.placement)
	if (options.classes) element.setAttribute("data-tooltip-classes", options.classes.join(" "))
	if (options.delay !== undefined) element.setAttribute("data-tooltip-delay", options.delay)
}

export type { TooltipOptions }
