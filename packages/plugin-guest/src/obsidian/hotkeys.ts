import type { CommandInfo } from "../host"
import { reportMissing } from "../missing"
import type { Commands } from "./commands"

type Hotkeys = CommandInfo["hotkeys"]

/** Undocumented. It knows the hotkeys that this plugin suggests, not those that the user chose. */
export class HotkeyManager {
	readonly #commands: Commands

	constructor(commands: Commands) {
		this.#commands = commands
	}

	get customKeys(): Record<string, Hotkeys> {
		reportMissing("app.hotkeyManager.customKeys (the hotkeys that the user chose)")
		return {}
	}

	get defaultKeys(): Record<string, Hotkeys> {
		return Object.fromEntries(
			Object.values(this.#commands.commands).map(({ id, hotkeys }) => [id, hotkeys ?? []]),
		)
	}

	getHotkeys(id: string): Hotkeys | undefined {
		return this.customKeys[id]
	}

	getDefaultHotkeys(id: string): Hotkeys | undefined {
		return this.#commands.commands[id]?.hotkeys
	}

	addDefaultHotkeys(id: string, hotkeys: Hotkeys): void {
		const command = this.#commands.findCommand(id)
		if (!command) return
		command.hotkeys = [...(command.hotkeys ?? []), ...hotkeys]
		this.#commands.$announce(command)
	}
}
