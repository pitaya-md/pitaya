import type { EditorRuntimeExtension, EditorRuntimeModules } from "@pitaya/editor/types"

import type { WritingContext } from "@/features/workspace/workspaceProtocol"

const LIST_ITEM_PATTERN = /^\s*(?:[-*+]|\d+[.)])\s/

export function isListItem(line: string): boolean {
	return LIST_ITEM_PATTERN.test(line)
}

/** Reports only a change of context, because the cursor moves with each letter. */
export function writingContextExtension(
	runtime: EditorRuntimeModules,
	report: (context: WritingContext) => void,
): EditorRuntimeExtension {
	let last: WritingContext = "text"
	return runtime.view.EditorView.updateListener.of(({ docChanged, selectionSet, state }) => {
		if (!docChanged && !selectionSet) return
		const { empty, head } = state.selection.main
		const inList = isListItem(state.doc.lineAt(head).text)
		const context = empty ? (inList ? "list" : "text") : "selection"
		if (context === last) return
		last = context
		report(context)
	})
}
