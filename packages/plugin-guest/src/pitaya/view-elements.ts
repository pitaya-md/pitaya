import type { Element, HTMLInputElement, HTMLSelectElement } from "../dom/element"
import type { Event } from "../dom/events"
import { createHtml } from "../dom/extensions"
import { setIcon } from "../obsidian/icons"

export type RenderMarkdown = (markdown: string, into: Element) => void

/** What an element of a view has to be after a render. Elements that fit stay, so fields keep the focus. */
export interface ViewElement {
	tag: string
	key?: string
	classes?: string
	attributes?: Record<string, string | number | undefined>
	text?: string
	icon?: string
	markdown?: string
	value?: string
	checked?: boolean
	disabled?: boolean
	on?: Record<string, (element: Element) => void>
	children?: ViewElement[]
}

const shown = new WeakMap<Element, ViewElement>()

function isEntered(element: Element, value: string): boolean {
	const { value: entered, type } = element as HTMLInputElement
	if (entered === value) return true
	return type === "number" && entered !== "" && value !== "" && Number(entered) === Number(value)
}

function setValue(element: Element, value: string): void {
	if (!isEntered(element, value)) (element as HTMLInputElement | HTMLSelectElement).value = value
}

function create(description: ViewElement): Element {
	const element = createHtml(description.tag)
	for (const type of Object.keys(description.on ?? {})) {
		element.addEventListener(type, (event: Event) => {
			const handler = shown.get(element)?.on?.[type]
			if (!handler) return
			event.stopPropagation()
			handler(element)
		})
	}
	return element
}

function sameEvents(one: ViewElement, other: ViewElement): boolean {
	return Object.keys(one.on ?? {}).join() === Object.keys(other.on ?? {}).join()
}

function update(element: Element, next: ViewElement, renderMarkdown: RenderMarkdown): void {
	const before = shown.get(element)
	shown.set(element, next)
	if (before?.classes !== next.classes) element.className = next.classes ?? ""
	const names = new Set([
		...Object.keys(before?.attributes ?? {}),
		...Object.keys(next.attributes ?? {}),
	])
	for (const name of names) {
		const value = next.attributes?.[name]
		if (before?.attributes?.[name] === value) continue
		if (value === undefined) element.removeAttribute(name)
		else element.setAttribute(name, `${value}`)
	}
	if (next.icon !== undefined && before?.icon !== next.icon) setIcon(element, next.icon)
	if (next.text !== undefined && before?.text !== next.text) element.textContent = next.text
	if (next.markdown !== undefined && before?.markdown !== next.markdown) {
		renderMarkdown(next.markdown, element)
	}
	if (next.children) patch(element, next.children, renderMarkdown)
	const control = element as HTMLInputElement
	if (next.disabled !== undefined) control.disabled = next.disabled
	if (next.checked !== undefined && control.checked !== next.checked) control.checked = next.checked
	if (next.value !== undefined) setValue(element, next.value)
}

/** Makes the children of `parent` what `next` describes. */
export function patch(parent: Element, next: ViewElement[], renderMarkdown: RenderMarkdown): void {
	const known = new Map<string, Element>()
	const keyOf = (description: ViewElement, position: number) =>
		`${description.tag}:${description.key ?? position}`
	;[...parent.children].forEach((child, position) => {
		const description = shown.get(child)
		if (description) known.set(keyOf(description, position), child)
	})
	const elements = next.map((description, position) => {
		const key = keyOf(description, position)
		const old = known.get(key)
		const before = old && shown.get(old)
		if (!old || !before || !sameEvents(before, description)) return create(description)
		known.delete(key)
		return old
	})
	const kept = new Set(elements)
	for (const child of [...parent.children]) if (!kept.has(child)) child.remove()
	elements.forEach((element, position) => {
		const there = parent.children[position] ?? null
		if (there !== element) parent.insertBefore(element, there)
		const description = next[position]
		if (description) update(element, description, renderMarkdown)
	})
}
