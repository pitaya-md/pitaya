import { type CommandEntry, executeCommand } from "@pitaya/commands"

import { isNoteCommand } from "@/features/editor/noteCommands"
import { noteEditors } from "@/features/editor/noteEditors"
import { toast } from "@/features/feedback/useToast"
import { showActiveNote } from "@/features/navigation/routes"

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

/** A command of the editor changes the open note, so the note is shown before it runs. */
export function runAction(command: CommandEntry, query: string): void {
	const run = () => {
		executeCommand(command.id, { input: query, source: "palette" })
	}
	if (!isNoteCommand(command.id)) return run()
	const filePath = showActiveNote()
	if (filePath) {
		noteEditors.whenInFront(filePath, () => {
			noteEditors
				.returnToCursor()
				.then(run)
				.catch((error) => console.error("[Command failed]", error))
		})
	} else toast("Open a note first")
}
