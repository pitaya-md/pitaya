import type * as State from "@codemirror/state"
import type * as View from "@codemirror/view"
import type { HTMLElement } from "../dom/element"
import type { Editor } from "./editor"
import { difference } from "./text-change"

const state = () => require("@codemirror/state") as typeof State
const view = () => require("@codemirror/view") as typeof View

let livePreview: State.StateField<boolean> | undefined

/** Whether the editor shows a note with its formatting, which the one of Pitaya does. */
export function livePreviewField(): State.StateField<boolean> {
	livePreview ??= state().StateField.define({ create: () => true, update: (value) => value })
	return livePreview
}

/** Its elements are those of the document here, not of a browser. */
export function elementsOf(cm: View.EditorView): { contentDOM: HTMLElement } {
	return cm as unknown as { contentDOM: HTMLElement }
}

/** What a person sees in place of a view that cannot draw. */
interface Shown {
	focus(): void
	blur(): void
	hasFocus(): boolean
}

/** A view that keeps the state and runs extensions, while something else shows the text. */
export function hiddenView(config: View.EditorViewConfig, shown: Shown): View.EditorView {
	const cm = new (view().EditorView)(config)
	const { contentDOM } = elementsOf(cm)
	cm.focus = () => shown.focus()
	contentDOM.focus = () => shown.focus()
	contentDOM.blur = () => shown.blur()
	cm.posAtCoords = (() => cm.state.doc.length) as typeof cm.posAtCoords
	cm.coordsAtPos = () => null
	Object.defineProperty(cm, "hasFocus", { get: () => shown.hasFocus() })
	return cm
}

/**
 * The view of the note that the host edits. Undocumented, and plugins use it to follow a place in
 * the text and to change it. It takes the text of the host whenever a plugin reads its state.
 */
export function viewOfNote(editor: Editor): View.EditorView {
	const { EditorState, EditorSelection } = state()
	const { EditorView } = view()
	const stateProperty = Object.getOwnPropertyDescriptor(EditorView.prototype, "state")
	let path: string | null = null
	let isSyncing = true

	const rangesOf = () =>
		editor.$ranges().map(({ anchor, head }) => EditorSelection.range(anchor, head))
	const create = () => {
		const note = editor.$read()
		path = note.path
		return EditorState.create({
			doc: note.text,
			selection: EditorSelection.create(rangesOf()),
			extensions: [EditorState.allowMultipleSelections.of(true), livePreviewField()],
		})
	}
	const current = (): State.EditorState => stateProperty?.get?.call(cm)
	const sync = () => {
		const note = editor.$read()
		if (note.path !== path) {
			cm.setState(create())
			return
		}
		const text = current().doc.toString()
		const selection = EditorSelection.create(rangesOf())
		const isChanged = text !== note.text
		if (!isChanged && current().selection.eq(selection)) return
		cm.dispatch({ changes: isChanged ? difference(text, note.text) : undefined, selection })
	}

	const cm = hiddenView(
		{
			state: create(),
			dispatchTransactions(transactions, view) {
				const last = transactions.at(-1)
				if (isSyncing || !last) {
					view.update(transactions)
					return
				}
				const changes = transactions.map((it) => it.changes).reduce((all, it) => all.compose(it))
				const edits: { from: number; to: number; insert: string }[] = []
				changes.iterChanges((from, to, _from, _to, insert) => {
					edits.push({ from, to, insert: insert.toString() })
				})
				isSyncing = true
				try {
					if (edits.length > 0 || transactions.some((it) => it.selection)) {
						const selections = last.state.selection.ranges
						editor.$edit(
							edits,
							selections.map(({ anchor, head }) => ({ anchor, head })),
						)
					}
					view.update(transactions)
				} finally {
					isSyncing = false
				}
			},
		},
		{
			focus: () => editor.focus(),
			blur: () => editor.blur(),
			hasFocus: () => editor.hasFocus(),
		},
	)
	Object.defineProperty(cm, "state", {
		get() {
			if (!isSyncing) {
				isSyncing = true
				try {
					sync()
				} finally {
					isSyncing = false
				}
			}
			return current()
		},
	})
	isSyncing = false
	return cm
}
