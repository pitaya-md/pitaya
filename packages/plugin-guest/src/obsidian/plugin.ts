import type { HostClient } from "../client"
import type { HTMLElement } from "../dom/element"
import type { MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import type { PluginManifest } from "../host"
import { reportMissing } from "../missing"
import type { App } from "./app"
import type { Command } from "./commands"
import { Component } from "./component"
import { setIcon, setTooltip } from "./icons"
import {
	type MarkdownPostProcessor,
	type MarkdownPostProcessorContext,
	MarkdownPreviewRenderer,
} from "./markdown"
import type { PluginSettingTab } from "./settings"
import type { EditorSuggest } from "./suggest"
import type { ObsidianProtocolHandler, ViewCreator } from "./workspace"

const DATA_FILE = "data.json"

export abstract class Plugin extends Component {
	app: App
	manifest: PluginManifest
	settings?: unknown

	constructor(app: App, manifest: PluginManifest) {
		super()
		this.app = app
		this.manifest = manifest
	}

	get $client(): HostClient {
		return this.app.$client
	}

	addRibbonIcon(
		icon: string,
		title: string,
		callback: (event: MouseEvent) => unknown,
	): HTMLElement {
		const element = createHtml("div", "clickable-icon side-dock-ribbon-action") as HTMLElement
		setIcon(element, icon)
		setTooltip(element, title)
		element.addEventListener("click", (event) =>
			this.app.$answer(title, () => callback(event as MouseEvent)),
		)
		const { leftRibbon } = this.app.workspace
		const item = {
			id: `${this.manifest.id}:${title}`,
			title,
			icon,
			hidden: false,
			buttonEl: element,
			callback,
		}
		leftRibbon.items.push(item)
		leftRibbon.ribbonItemsEl.appendChild(element)
		this.register(() => {
			leftRibbon.items.splice(leftRibbon.items.indexOf(item) >>> 0, 1)
			element.remove()
		})
		this.$client.emit({ type: "ribbon-added", icon, title, node: element.$id })
		return element
	}

	addStatusBarItem(): HTMLElement {
		const cls = `status-bar-item plugin-${this.manifest.id}`
		const element = createHtml("div", cls, undefined, this.app.dom.statusBarEl) as HTMLElement
		this.register(() => element.remove())
		this.$client.emit({ type: "status-bar-added", node: element.$id })
		return element
	}

	addCommand(command: Command): Command {
		const id = `${this.manifest.id}:${command.id}`
		command.id = id
		command.name = `${this.manifest.name}: ${command.name}`
		this.app.commands.addCommand(command)
		this.register(() => this.app.commands.removeCommand(id))
		return command
	}

	removeCommand(commandId: string): void {
		this.app.commands.removeCommand(`${this.manifest.id}:${commandId}`)
	}

	addSettingTab(tab: PluginSettingTab): void {
		this.app.setting.pluginTabs.push(tab)
		tab.update()
		this.register(() => {
			const { pluginTabs, activeTab } = this.app.setting
			if (activeTab === tab) this.app.setting.close()
			pluginTabs.splice(pluginTabs.indexOf(tab), 1)
		})
		this.$client.emit({ type: "setting-tab-added", name: this.manifest.name })
	}

	registerView(type: string, creator: ViewCreator): void {
		const { workspace } = this.app
		if (workspace.$creators.has(type)) {
			throw new Error(`Attempting to register an existing view type "${type}"`)
		}
		workspace.$creators.set(type, creator)
		this.$client.emit({ type: "view-added", viewType: type })
		this.register(() => {
			workspace.$creators.delete(type)
			this.$client.emit({ type: "view-removed", viewType: type })
			workspace.detachLeavesOfType(type)
		})
	}

	registerExtensions(extensions: string[], viewType: string): void {
		const { $extensions } = this.app.workspace
		for (const extension of extensions) $extensions.set(extension, viewType)
		this.$client.emit({ type: "extensions-added", extensions, viewType })
		this.register(() => {
			for (const extension of extensions) $extensions.delete(extension)
		})
	}

	registerHoverLinkSource(id: string, info: unknown): void {
		this.app.workspace.registerHoverLinkSource(id, info)
	}

	registerPropertyType(_name: string, _type: string): void {
		reportMissing("Plugin.registerPropertyType")
	}

	registerMarkdownPostProcessor(
		processor: MarkdownPostProcessor,
		sortOrder?: number,
	): MarkdownPostProcessor {
		MarkdownPreviewRenderer.registerPostProcessor(processor, sortOrder)
		this.register(() => MarkdownPreviewRenderer.unregisterPostProcessor(processor))
		return processor
	}

	registerMarkdownCodeBlockProcessor(
		language: string,
		handler: (
			source: string,
			element: HTMLElement,
			context: MarkdownPostProcessorContext,
		) => unknown,
		sortOrder?: number,
	): MarkdownPostProcessor {
		return this.registerMarkdownPostProcessor(
			MarkdownPreviewRenderer.createCodeBlockPostProcessor(language, handler),
			sortOrder,
		)
	}

	registerBasesView(_viewId: string): boolean {
		reportMissing("Plugin.registerBasesView")
		return false
	}

	registerEditorExtension(_extension: unknown): void {
		reportMissing("Plugin.registerEditorExtension (editor extensions do not run)")
	}

	registerCodeMirror(_callback: unknown): void {
		reportMissing("Plugin.registerCodeMirror (CodeMirror 5 editors do not exist)")
	}

	registerObsidianProtocolHandler(action: string, handler: ObsidianProtocolHandler): void {
		const { protocolHandlers } = this.app.workspace
		if (protocolHandlers.has(action)) throw new Error(`"${action}" already has a link handler`)
		protocolHandlers.set(action, handler)
		this.$client.emit({ type: "link-handler-added", action })
		this.register(() => protocolHandlers.delete(action))
	}

	registerCliHandler(command: string): void {
		reportMissing(`Plugin.registerCliHandler (${command})`)
	}

	registerEditorSuggest(suggest: EditorSuggest<unknown>): void {
		const { suggests } = this.app.workspace.editorSuggest
		suggests.push(suggest)
		if (suggests.length === 1) this.$client.emit({ type: "suggests-added" })
		this.register(() => suggests.splice(suggests.indexOf(suggest), 1))
	}

	async loadData(): Promise<unknown> {
		const text = await this.$client.call<string | null>({ type: "data.read", name: DATA_FILE })
		return text === null || text.trim() === "" ? null : JSON.parse(text)
	}

	async saveData(data: unknown): Promise<void> {
		await this.$client.call({
			type: "data.write",
			name: DATA_FILE,
			text: JSON.stringify(data, null, 2),
		})
	}

	onUserEnable(): void {}
}
