import { executeCommand } from "@/commands"
import type { CommandEntry } from "@/commands/types"
import { isNoteCommand } from "@/features/editor/noteCommands"
import { noteEditors } from "@/features/editor/noteEditors"
import { toast } from "@/features/feedback/useToast"
import { showActiveNote } from "@/features/navigation/routes"
import { mayWriteInNote } from "@/features/plugins/pluginsStore"

export const ACTIONS_PREFIX = ">"

export function matchActions(commands: readonly CommandEntry[], query: string): CommandEntry[] {
	const terms = query.toLowerCase().split(/\s+/).filter(Boolean)
	return commands.filter((command) => {
		const words = [command.label, command.category, ...(command.aliases ?? [])]
			.join(" ")
			.toLowerCase()
		return terms.every((term) => words.includes(term))
	})
}

/** The open note is shown before a command that may change it runs. */
export function runAction(command: CommandEntry, query: string): void {
	const run = () => {
		executeCommand(command.id, { input: query, source: "palette" })
	}
	const isOfNote = isNoteCommand(command.id)
	if (!isOfNote && !mayWriteInNote(command.id)) {
		run()
		return
	}
	const filePath = showActiveNote()
	if (filePath) {
		noteEditors.whenInFront(filePath, () => {
			noteEditors
				.returnToCursor()
				.then(run)
				.catch((error) => console.error("[Command failed]", error))
		})
	} else if (isOfNote) toast("Open a note first")
	else run()
}
