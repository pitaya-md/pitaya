import type {
	EditorRuntimeExtension,
	EditorRuntimeModules,
	EditorRuntimeView,
} from "@pitaya/editor/types"

import type { WritingContext } from "@/features/workspace/workspaceProtocol"

const LIST_ITEM_PATTERN = /^\s*(?:[-*+]|\d+[.)])\s/

export function isListItem(line: string): boolean {
	return LIST_ITEM_PATTERN.test(line)
}

function readContext(state: EditorRuntimeView["state"]): WritingContext {
	const { empty, head } = state.selection.main
	if (!empty) return "selection"
	return isListItem(state.doc.lineAt(head).text) ? "list" : "text"
}

/** Reports a change of context, and the context of each note that opens. */
export function writingContextExtension(
	runtime: EditorRuntimeModules,
	report: (context: WritingContext) => void,
): EditorRuntimeExtension {
	return runtime.view.ViewPlugin.define((view) => {
		let last = readContext(view.state)
		report(last)
		return {
			update({ docChanged, selectionSet, state }) {
				if (!docChanged && !selectionSet) return
				const context = readContext(state)
				if (context === last) return
				last = context
				report(context)
			},
		}
	})
}
