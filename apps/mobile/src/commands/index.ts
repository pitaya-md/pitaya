import { CommandRegistry } from "./CommandRegistry"
import type { CommandEntry, CommandExecutionContext } from "./types"

export { CommandRegistry } from "./CommandRegistry"
export {
	normalizeRecentCommandIds,
	pushRecentCommandId,
	RECENT_COMMAND_LIMIT,
} from "./recentCommands"
export type {
	CommandEntry,
	CommandExecutionContext,
	CommandHotkey,
	CommandHotkeyScope,
	CommandIcon,
	CommandIconRenderer,
	CommandRegistrySnapshot,
	CommandRegistrySubscriber,
	VimCommandChoice,
} from "./types"
export {
	buildVimCommandChoices,
	getPrimaryVimCommandName,
	normalizeVimCommandName,
} from "./vimNames"

export const commandRegistry = new CommandRegistry()

export function registerCommands(commands: readonly CommandEntry[]): () => void {
	return commandRegistry.registerMany(commands)
}

export function executeCommand(
	id: string,
	context: CommandExecutionContext = { source: "api" },
): boolean {
	return commandRegistry.execute(id, context)
}
