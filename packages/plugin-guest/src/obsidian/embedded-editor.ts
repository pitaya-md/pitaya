import type * as Commands from "@codemirror/commands"
import type * as State from "@codemirror/state"
import type * as View from "@codemirror/view"
import type { HTMLElement, HTMLTextAreaElement } from "../dom/element"
import { ClipboardEvent, FocusEvent, type KeyboardEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import type { EditorCommand, EditorEdit, EditorState } from "../host"
import type { App } from "./app"
import { Component } from "./component"
import { Editor } from "./editor"
import { elementsOf, hiddenView } from "./hidden-view"
import { difference } from "./text-change"

const state = () => require("@codemirror/state") as typeof State
const view = () => require("@codemirror/view") as typeof View
const commands = () => require("@codemirror/commands") as typeof Commands

/** What a plugin says the editor belongs to. */
interface EditorOwner {
	app: App
	editor?: Editor | null
	editMode?: unknown
}

/** The editor API on a CodeMirror state that no person sees. */
class EmbeddedText extends Editor {
	constructor(app: App, cm: View.EditorView) {
		super(app.$client)
		this.$view = cm
	}

	override get $isShown(): boolean {
		return true
	}

	override $read(): EditorState {
		const { doc, selection } = this.cm.state
		this.$lineStarts = null
		return {
			path: null,
			version: 0,
			text: doc.toString(),
			selections: selection.ranges.map(({ anchor, head }) => ({ anchor, head })),
			focused: this.cm.hasFocus,
		}
	}

	override $edit(changes: EditorEdit["changes"], selections: EditorEdit["selections"]): void {
		const [first] = selections ?? []
		this.cm.dispatch({ changes, ...(first && { selection: first }) })
	}

	override $run(command: EditorCommand): void {
		if (command === "focus") this.cm.focus()
		else if (command === "blur") elementsOf(this.cm).contentDOM.blur()
		else commands()[command](this.cm)
	}

	/** Undocumented, with the next one. */
	newlineAndIndentContinueMarkdownList(): void {
		const { line, ch } = this.getCursor()
		const text = this.getLine(line).slice(0, ch)
		const [, indent = "", mark = "", rest = ""] =
			/^(\s*)((?:[-*+]|\d+[.)])\s+(?:\[.\]\s+)?)?(.*)$/s.exec(text) ?? []
		if (mark && !rest) this.replaceRange("", { line, ch: 0 }, { line, ch })
		else this.replaceSelection(`\n${indent}${mark.replace(/\[.\]/, "[ ]")}`)
	}

	newlineAndIndentOnly(): void {
		commands().insertNewlineAndIndent(this.cm)
	}
}

/**
 * Undocumented. Plugins extend it for a field of their own, such as the text of a card. CodeMirror
 * cannot draw here, so a plain text field shows the text, and CodeMirror keeps the state and runs
 * the extensions of the plugin.
 */
export class MarkdownEditor extends Component {
	readonly app: App
	readonly containerEl: HTMLElement
	readonly owner: EditorOwner
	readonly editorEl: HTMLElement
	readonly editor: EmbeddedText
	readonly #field: HTMLTextAreaElement
	#isBuilt = false

	constructor(app: App, containerEl: HTMLElement, owner: EditorOwner) {
		super()
		this.app = app
		this.containerEl = containerEl
		this.owner = owner
		this.editorEl = createHtml(
			"div",
			"markdown-source-view cm-s-obsidian mod-cm6 embedded-editor",
			undefined,
			containerEl,
		) as HTMLElement
		this.#field = createHtml("textarea", undefined, undefined, this.editorEl) as HTMLTextAreaElement
		// The host leaves this key to the extensions, which often close the field with it.
		this.#field.setAttribute("data-enter", "plugin")
		const hidden = createHtml("div", undefined, undefined, this.editorEl) as HTMLElement
		hidden.style.display = "none"
		const field = this.#field
		const cm = hiddenView(
			{ state: this.#createState("", []), parent: hidden as never },
			{
				focus: () => field.focus(),
				blur: () => field.blur(),
				hasFocus: () => field.ownerDocument?.activeElement === field,
			},
		)
		this.editor = new EmbeddedText(app, cm)
		this.#listen()
		this.#show()
	}

	get cm(): View.EditorView {
		return this.editor.cm
	}

	get activeCM(): View.EditorView {
		return this.editor.cm
	}

	set(text: string, _clear = false): void {
		if (this.#isBuilt) {
			const { length } = this.cm.state.doc
			this.cm.dispatch({ changes: { from: 0, to: length, insert: text } })
			return
		}
		this.#isBuilt = true
		this.cm.setState(this.#createState(text, this.buildLocalExtensions()))
		this.#show()
	}

	get(): string {
		return this.editor.getValue()
	}

	onUpdate(_update: View.ViewUpdate, _changed: boolean): void {}

	buildLocalExtensions(): State.Extension[] {
		return []
	}

	getLocalExtensions(): State.Extension[] {
		return this.buildLocalExtensions()
	}

	getDynamicExtensions(): State.Extension[] {
		return []
	}

	updateBottomPadding(_height?: number): void {}

	focus(): void {
		this.cm.focus()
	}

	/** CodeMirror measures and listens until it is told to stop. */
	destroy(): void {
		this.cm.destroy()
		this.editorEl.remove()
	}

	override unload(): void {
		super.unload()
		this.destroy()
	}

	#createState(doc: string, extensions: State.Extension[]): State.EditorState {
		return state().EditorState.create({
			doc,
			extensions: [
				commands().history(),
				...extensions,
				view().EditorView.updateListener.of((update) => {
					this.#show()
					// A pointer gives the focus too when it puts the caret somewhere.
					if (update.transactions.some((it) => it.isUserEvent("select.pointer"))) this.focus()
					this.onUpdate(update, update.docChanged)
				}),
			],
		})
	}

	#show(): void {
		const field = this.#field
		const { doc, selection } = this.cm.state
		const text = doc.toString()
		if (field.value !== text) field.value = text
		const { from, to } = selection.main
		if (field.selectionStart !== from || field.selectionEnd !== to) {
			field.setSelectionRange(from, to)
		}
		field.setAttribute("rows", `${Math.max(1, doc.lines)}`)
		const { contentDOM } = elementsOf(this.cm)
		for (const [name, source] of [
			["placeholder", "aria-placeholder"],
			["accesskey", "accesskey"],
			["aria-label", "aria-label"],
		] as const) {
			const value = contentDOM.getAttribute(source)
			if (value === null) field.removeAttribute(name)
			else if (field.getAttribute(name) !== value) field.setAttribute(name, value)
		}
	}

	#follow(userEvent?: string): void {
		const { value, selectionStart, selectionEnd } = this.#field
		const text = this.cm.state.doc.toString()
		const selection = { anchor: selectionStart ?? 0, head: selectionEnd ?? 0 }
		const { from, to } = this.cm.state.selection.main
		const isMoved = selection.anchor !== from || selection.head !== to
		if (value === text && !isMoved) return
		const changes = value === text ? undefined : difference(text, value)
		this.cm.dispatch({ changes, selection, userEvent })
		// An extension can refuse the change or make another of it.
		this.#show()
	}

	#listen(): void {
		const field = this.#field
		const { contentDOM } = elementsOf(this.cm)
		field.addEventListener("input", () => this.#follow("input.type"))
		field.addEventListener("selectionchange", () => this.#follow())
		field.addEventListener("keydown", (event) => {
			this.#follow()
			const { key, ctrlKey, metaKey, altKey } = event as KeyboardEvent
			if (view().runScopeHandlers(this.cm, event as never, "editor")) event.preventDefault()
			else if (key === "Enter" && !ctrlKey && !metaKey && !altKey) {
				commands().insertNewlineAndIndent(this.cm)
			}
		})
		for (const name of ["focus", "blur", "focusin", "focusout"]) {
			field.addEventListener(name, () => {
				contentDOM.dispatchEvent(new FocusEvent(name))
			})
		}
		field.addEventListener("paste", (event) => {
			const { clipboardData } = event as ClipboardEvent
			const copy = new ClipboardEvent("paste", { cancelable: true, clipboardData })
			contentDOM.dispatchEvent(copy)
			if (copy.defaultPrevented) event.preventDefault()
		})
	}
}

export class EmbeddedMarkdownEditor extends MarkdownEditor {}
