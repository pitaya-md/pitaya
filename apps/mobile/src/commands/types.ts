export type CommandHotkeyScope = "global" | "editor" | "file-explorer"

export interface CommandHotkey {
	defaultKeys: string
	scope: CommandHotkeyScope
	enabled?: boolean
}

export interface CommandExecutionContext {
	source: "palette" | "hotkey" | "slash" | "api" | "menu" | "test"
	input?: string
	payload?: unknown
}

export type CommandIconRenderer = (props: { className?: string }) => unknown
export type CommandIcon = string | CommandIconRenderer

export interface CommandEntry {
	id: string
	label: string
	category: string
	aliases?: string[]
	icon?: CommandIcon
	hotkey?: CommandHotkey
	execute: (context: CommandExecutionContext) => void | Promise<void>
}

export type CommandRegistrySubscriber = () => void

export interface CommandRegistrySnapshot {
	version: number
	commands: CommandEntry[]
}
