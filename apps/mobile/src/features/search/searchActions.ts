import { type CommandEntry, executeCommand } from "@pitaya/commands"

import { toast } from "@/features/feedback/useToast"
import { showActiveNote } from "@/features/navigation/routes"
import { isEditorCommand } from "@/features/workspace/workspaceChannel"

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
	if (isEditorCommand(command.id) && !showActiveNote()) {
		toast("Open a note first")
		return
	}
	executeCommand(command.id, { input: query, source: "palette" })
}
