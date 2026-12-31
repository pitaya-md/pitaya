import type { Element, HTMLElement, HTMLInputElement } from "../dom/element"
import { type Event, KeyboardEvent, type MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import { getCurrentDocument, type Node } from "../dom/node"
import { reportMissing } from "../missing"
import type { App } from "./app"
import type { Editor, EditorPosition } from "./editor"
import { Scope } from "./keymap"
import { placeBeside } from "./placement"
import { Modal } from "./popups"
import {
	type Matcher,
	prepareFuzzySearch,
	renderMatches,
	type SearchResult,
	sortSearchResults,
} from "./search"
import type { TFile } from "./vault"

type SelectionEvent = MouseEvent | KeyboardEvent

export interface Instruction {
	command: string
	purpose: string
}

function div(cls: string, parent: Node | null = null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

function renderInstructions(element: HTMLElement, instructions: Instruction[]): void {
	element.replaceChildren(
		...instructions.map(({ command, purpose }) => {
			const row = div("prompt-instruction")
			createHtml("span", { cls: "prompt-instruction-command", text: command }, undefined, row)
			createHtml("span", { text: purpose }, undefined, row)
			return row
		}),
	)
}

interface ListOwner<Value> {
	renderSuggestion(value: Value, element: HTMLElement): void
	selectSuggestion(value: Value, event: SelectionEvent): void
}

/** The list of suggestions that every suggest surface shows. */
class SuggestionList<Value> {
	values: Value[] = []
	suggestions: HTMLElement[] = []
	selectedItem = 0
	readonly #owner: ListOwner<Value>
	readonly #element: HTMLElement

	constructor(owner: ListOwner<Value>, element: HTMLElement, scope: Scope) {
		this.#owner = owner
		this.#element = element
		const step = (offset: number) => () => {
			if (this.values.length > 0) {
				this.setSelectedItem((this.selectedItem + offset + this.values.length) % this.values.length)
			}
			return false
		}
		scope.register([], "ArrowDown", step(1))
		scope.register([], "ArrowUp", step(-1))
		scope.register([], "Enter", (event) => {
			this.useSelectedItem(event)
			return false
		})
	}

	setSuggestions(values: Value[]): void {
		this.values = values
		this.suggestions = values.map((value, index) => {
			const element = div("suggestion-item")
			this.#owner.renderSuggestion(value, element)
			element.addEventListener("click", (event) => {
				this.setSelectedItem(index)
				this.useSelectedItem(event as MouseEvent)
			})
			element.addEventListener("mousemove", () => this.setSelectedItem(index))
			return element
		})
		this.#element.replaceChildren(...this.suggestions)
		this.setSelectedItem(0)
	}

	setSelectedItem(index: number): void {
		this.suggestions[this.selectedItem]?.classList.remove("is-selected")
		this.selectedItem = index
		this.suggestions[index]?.classList.add("is-selected")
	}

	useSelectedItem(event: SelectionEvent): boolean {
		const value = this.values[this.selectedItem]
		if (value === undefined) return false
		this.#owner.selectSuggestion(value, event)
		return true
	}
}

export abstract class SuggestModal<Value> extends Modal {
	limit = 100
	emptyStateText = "No results found."
	inputEl: HTMLInputElement
	resultContainerEl: HTMLElement
	chooser: SuggestionList<Value>
	$instructionsEl: HTMLElement | null = null
	$generation = 0

	constructor(app: App) {
		super(app)
		this.containerEl.classList.add("mod-prompt")
		this.modalEl.className = "prompt"
		const row = div("prompt-input-container")
		this.inputEl = createHtml(
			"input",
			{ cls: "prompt-input", type: "text", attr: { autocapitalize: "off", spellcheck: "false" } },
			undefined,
			row,
		) as HTMLInputElement
		this.resultContainerEl = div("prompt-results")
		this.modalEl.replaceChildren(row, this.resultContainerEl)
		this.chooser = new SuggestionList<Value>(this, this.resultContainerEl, this.scope)
		this.inputEl.addEventListener("input", () => this.updateSuggestions())
	}

	override open(): void {
		super.open()
		this.inputEl.focus()
		this.updateSuggestions()
	}

	setPlaceholder(placeholder: string): void {
		this.inputEl.setAttribute("placeholder", placeholder)
	}

	setInstructions(instructions: Instruction[]): void {
		this.$instructionsEl ??= div("prompt-instructions", this.modalEl)
		renderInstructions(this.$instructionsEl, instructions)
	}

	onNoSuggestion(): void {
		this.chooser.setSuggestions([])
		if (this.emptyStateText) {
			createHtml(
				"div",
				{ cls: "suggestion-empty", text: this.emptyStateText },
				undefined,
				this.resultContainerEl,
			)
		}
	}

	selectSuggestion(value: Value, event: SelectionEvent): void {
		this.close()
		this.onChooseSuggestion(value, event)
	}

	selectActiveSuggestion(event: SelectionEvent): void {
		this.chooser.useSelectedItem(event)
	}

	abstract getSuggestions(query: string): Value[] | Promise<Value[]>
	abstract renderSuggestion(value: Value, element: HTMLElement): void
	abstract onChooseSuggestion(value: Value, event: SelectionEvent): void

	/** Undocumented. Plugins call it when what `getSuggestions` answers has changed. */
	updateSuggestions(): void {
		const generation = ++this.$generation
		const show = (values: Value[]) => {
			if (generation !== this.$generation) return
			if (values.length > 0) this.chooser.setSuggestions(values.slice(0, this.limit))
			else this.onNoSuggestion()
		}
		const values = this.getSuggestions(this.inputEl.value)
		if (values instanceof Promise) this.app.$watch(values.then(show))
		else show(values)
	}
}

export interface FuzzyMatch<Value> {
	item: Value
	match: SearchResult
}

function fuzzyMatches<Value>(
	items: Value[],
	matcher: Matcher,
	text: (item: Value) => string,
): FuzzyMatch<Value>[] {
	const matches: FuzzyMatch<Value>[] = []
	for (const item of items) {
		const match = matcher(text(item))
		if (match) matches.push({ item, match })
	}
	return matches
}

export abstract class FuzzySuggestModal<Value> extends SuggestModal<FuzzyMatch<Value>> {
	getSuggestions(query: string): FuzzyMatch<Value>[] {
		const matches = fuzzyMatches(this.getItems(), prepareFuzzySearch(query), (item) =>
			this.getItemText(item),
		)
		if (query.trim() !== "") sortSearchResults(matches)
		return matches
	}

	renderSuggestion({ item, match }: FuzzyMatch<Value>, element: HTMLElement): void {
		renderMatches(element, this.getItemText(item), match.matches)
	}

	onChooseSuggestion({ item }: FuzzyMatch<Value>, event: SelectionEvent): void {
		this.onChooseItem(item, event)
	}

	abstract getItems(): Value[]
	abstract getItemText(item: Value): string
	abstract onChooseItem(item: Value, event: SelectionEvent): void
}

export abstract class PopoverSuggest<Value> {
	app: App
	scope: Scope
	suggestEl = div("suggestion-container")
	isOpen = false
	suggestions: SuggestionList<Value>

	constructor(app: App, scope?: Scope) {
		this.app = app
		this.scope = scope ?? new Scope(app.scope)
		this.suggestions = new SuggestionList<Value>(
			this,
			div("suggestion", this.suggestEl),
			this.scope,
		)
		this.scope.register([], "Escape", () => {
			this.close()
			return false
		})
	}

	onHistoryBack(): void {
		this.close()
	}

	open(): void {
		if (this.isOpen) return
		this.isOpen = true
		;(getCurrentDocument().body as HTMLElement).appendChild(this.suggestEl)
		this.app.keymap.pushScope(this.scope)
	}

	close(): void {
		if (!this.isOpen) return
		this.isOpen = false
		this.suggestEl.remove()
		this.app.keymap.popScope(this.scope)
	}

	abstract renderSuggestion(value: Value, element: HTMLElement): void
	abstract selectSuggestion(value: Value, event: SelectionEvent): void

	$showSuggestions(values: Value[], limit: number, anchor: Element | null): void {
		if (values.length === 0) {
			this.close()
			return
		}
		if (anchor) placeBeside(this.suggestEl, anchor)
		this.suggestions.setSuggestions(limit > 0 ? values.slice(0, limit) : values)
		this.open()
	}
}

export abstract class AbstractInputSuggest<Value> extends PopoverSuggest<Value> {
	limit = 100
	textInputEl: HTMLElement
	$selected: ((value: Value, event: SelectionEvent) => unknown) | null = null
	$isPressed = false

	/** A press on the list takes the focus from the field, and the click comes only at its end. */
	readonly $followPress = (event: Event): void => {
		this.$isPressed =
			event.type === "mousedown" && this.suggestEl.contains(event.target as Node | null)
		if (getCurrentDocument().activeElement !== this.textInputEl) this.$closeSoon()
	}

	constructor(app: App, textInputEl: HTMLElement) {
		super(app)
		this.textInputEl = textInputEl
		const refresh = () => this.$refresh()
		textInputEl.addEventListener("focus", refresh)
		textInputEl.addEventListener("input", refresh)
		textInputEl.addEventListener("blur", () => this.$closeSoon())
	}

	override open(): void {
		if (this.isOpen) return
		super.open()
		const document = getCurrentDocument()
		document.addEventListener("mousedown", this.$followPress)
		document.addEventListener("mouseup", this.$followPress)
	}

	override close(): void {
		this.$isPressed = false
		const document = getCurrentDocument()
		document.removeEventListener("mousedown", this.$followPress)
		document.removeEventListener("mouseup", this.$followPress)
		super.close()
	}

	$closeSoon(): void {
		setTimeout(() => {
			if (!this.$isPressed) this.close()
		}, 100)
	}

	getValue(): string {
		return "value" in this.textInputEl
			? `${this.textInputEl.value}`
			: (this.textInputEl.textContent ?? "")
	}

	setValue(value: string): void {
		if ("value" in this.textInputEl) this.textInputEl.value = value
		else this.textInputEl.textContent = value
	}

	selectSuggestion(value: Value, event: SelectionEvent): void {
		this.$selected?.(value, event)
	}

	onSelect(callback: (value: Value, event: SelectionEvent) => unknown): this {
		this.$selected = callback
		return this
	}

	abstract getSuggestions(query: string): Value[] | Promise<Value[]>

	$refresh(): void {
		const show = (values: Value[]) =>
			this.$showSuggestions(values ?? [], this.limit, this.textInputEl)
		const values = this.getSuggestions(this.getValue())
		if (values instanceof Promise) this.app.$watch(values.then(show))
		else show(values)
	}
}

export interface EditorSuggestTriggerInfo {
	start: EditorPosition
	end: EditorPosition
	query: string
}

export interface EditorSuggestContext extends EditorSuggestTriggerInfo {
	editor: Editor
	file: TFile
}

export abstract class EditorSuggest<Value> extends PopoverSuggest<Value> {
	context: EditorSuggestContext | null = null
	limit = 100
	$instructionsEl: HTMLElement | null = null

	setInstructions(instructions: Instruction[]): void {
		this.$instructionsEl ??= div("prompt-instructions", this.suggestEl)
		renderInstructions(this.$instructionsEl, instructions)
	}

	override close(): void {
		super.close()
		this.context = null
	}

	abstract onTrigger(
		cursor: EditorPosition,
		editor: Editor,
		file: TFile | null,
	): EditorSuggestTriggerInfo | null

	abstract getSuggestions(context: EditorSuggestContext): Value[] | Promise<Value[]>

	/** Undocumented. Asks for suggestions at the cursor without waiting for the user to type. */
	trigger(_editor: Editor, _file: TFile, _force?: boolean): boolean {
		reportMissing("EditorSuggest.trigger")
		return false
	}

	/** What the host lists at the cursor, or `null` when this has nothing to suggest there. */
	async $offer(editor: Editor, file: TFile): Promise<EditorOffer | null> {
		const trigger = this.onTrigger(editor.getCursor(), editor, file)
		if (!trigger) {
			this.context = null
			return null
		}
		const context = { ...trigger, editor, file }
		this.context = context
		const values = ((await this.getSuggestions(context)) ?? []).slice(0, this.limit || undefined)
		if (this.context !== context || values.length === 0) return null
		return {
			from: editor.posToOffset(context.start),
			to: editor.posToOffset(context.end),
			items: values.map((value) => {
				const element = div("suggestion-item")
				this.renderSuggestion(value, element)
				const [label = "", ...details] = textsOf(element)
				return { label, detail: details.join(" ") }
			}),
			choose: (index, from, to) => {
				const value = values[index]
				if (value === undefined) return
				editor.$refresh()
				const [start, end] = [editor.offsetToPos(from), editor.offsetToPos(to)]
				this.context = { ...context, start, end }
				this.selectSuggestion(value, new KeyboardEvent("keydown", { key: "Enter" }))
				this.context = null
			},
		}
	}
}

/** The host draws the list in its own style, with the text of what the plugin rendered. */
export interface EditorOffer {
	from: number
	to: number
	items: { label: string; detail: string }[]
	choose(index: number, from: number, to: number): void
}

const blockTags = new Set(["DIV", "P", "SMALL", "UL", "LI"])

/** The text of each block in an element, without the empty ones. */
function textsOf(element: Element): string[] {
	const children = [...element.children]
	const texts = children.some((child) => blockTags.has(child.tagName))
		? children.flatMap(textsOf)
		: [element.textContent ?? ""]
	return texts.map((text) => text.trim()).filter((text) => text !== "")
}
