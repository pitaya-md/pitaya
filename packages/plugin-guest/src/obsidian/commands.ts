import type { HostClient } from "../client"
import type { CommandInfo } from "../host"
import { reportMissing } from "../missing"
import type { App } from "./app"
import type { Editor } from "./editor"
import { editorCommands } from "./formatting"
import type { MarkdownView } from "./views"

export interface Command {
	id: string
	name: string
	icon?: string
	mobileOnly?: boolean
	repeatable?: boolean
	callback?: () => unknown
	checkCallback?: (checking: boolean) => unknown
	editorCallback?: (editor: Editor, context: MarkdownView) => unknown
	editorCheckCallback?: (checking: boolean, editor: Editor, context: MarkdownView) => unknown
	hotkeys?: CommandInfo["hotkeys"]
}

export class Commands {
	readonly app: App
	readonly commands: Record<string, Command> = {}
	readonly $client: HostClient

	constructor(app: App, client: HostClient) {
		this.app = app
		this.$client = client
	}

	addCommand(command: Command): void {
		this.commands[command.id] = command
		if (!command.mobileOnly || this.app.$mobile) this.$announce(command)
	}

	/** Tells the host about a command, or about a change to one that it knows. */
	$announce(command: Command): void {
		this.$client.emit({
			type: "command-added",
			command: {
				id: command.id,
				name: command.name,
				icon: command.icon ?? null,
				hotkeys: command.hotkeys ?? [],
			},
		})
	}

	removeCommand(id: string): void {
		if (!(id in this.commands)) return
		delete this.commands[id]
		this.$client.emit({ type: "command-removed", id })
	}

	findCommand(id: string): Command | undefined {
		if (!(id in this.commands)) reportMissing(`app.commands.findCommand("${id}")`)
		return this.commands[id]
	}

	listCommands(): Command[] {
		reportMissing("app.commands.listCommands (only this plugin's commands are listed)")
		return Object.values(this.commands)
	}

	executeCommandById(id: string): boolean {
		const command = this.commands[id]
		const editorCommand = command ? undefined : editorCommands.get(id)
		if (editorCommand) {
			const editor = this.app.workspace.activeEditor?.editor
			if (editor) editorCommand(editor)
			return editor !== undefined
		}
		if (!command) {
			reportMissing(`app.commands.executeCommandById("${id}")`)
			return false
		}
		return this.executeCommand(command)
	}

	/** Published plugins rely on this call to run a command whose check hides it from the palette. */
	executeCommand(command: Command): boolean {
		const view = this.app.workspace.activeEditor
		if (command.editorCheckCallback) {
			if (!view) return false
			this.app.$follow(command.name, command.editorCheckCallback(false, view.editor, view))
		} else if (command.editorCallback) {
			if (!view) return false
			this.app.$follow(command.name, command.editorCallback(view.editor, view))
		} else if (command.checkCallback) this.app.$follow(command.name, command.checkCallback(false))
		else this.app.$follow(command.name, command.callback?.())
		return true
	}

	/** Runs what the user chose. A false answer means that it does not apply right now. */
	$choose(id: string): boolean {
		const command = this.commands[id]
		if (!command) throw new Error(`There is no command "${id}"`)
		return this.#applies(command) && this.executeCommand(command)
	}

	/** One whose check fails stays, so that the user hears of it when they run it. */
	$unavailable(): string[] {
		const applies = (command: Command) => {
			try {
				return this.#applies(command)
			} catch (error) {
				this.app.$report(error)
				return true
			}
		}
		return Object.keys(this.commands).filter((id) => !applies(this.commands[id] as Command))
	}

	#applies(command: Command): boolean {
		const view = this.app.workspace.activeEditor
		if (command.editorCheckCallback)
			return view !== null && Boolean(command.editorCheckCallback(true, view.editor, view))
		if (command.editorCallback) return view !== null
		return !command.checkCallback || Boolean(command.checkCallback(true))
	}
}
