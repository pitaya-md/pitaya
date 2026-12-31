import { type HostClient, HostError } from "../client"
import type { HTMLElement } from "../dom/element"
import { attribute } from "../failure"
import type {
	EncodedProperty,
	FoundFolds,
	HostMessage,
	PlatformInfo,
	PluginManifest,
	TextReplacement,
} from "../host"
import { nameApi } from "../missing"
import type { PluginRunner } from "../runner"
import { App } from "./app"
import { setEventErrorReporter } from "./component"
import { installObsidianGlobals } from "./globals"
import { setCurrentApp } from "./markdown"
import { Plugin } from "./plugin"
import { closeMenu, Menu, Notice } from "./popups"
import { type RenderedSection, SectionRenderer, type SectionToRender } from "./sections"

type PluginClass = new (app: App, manifest: PluginManifest) => Plugin

const platformClasses: Record<PlatformInfo["os"], string> = {
	macos: "mod-macos",
	windows: "mod-windows",
	linux: "mod-linux",
	ios: "is-ios",
	android: "is-android",
}

async function ifPermitted(read: () => unknown): Promise<void> {
	try {
		await read()
	} catch (error) {
		if (!(error instanceof HostError && error.code === "permission-denied")) throw error
	}
}

export class ObsidianRunner implements PluginRunner {
	readonly #app: App
	readonly #manifest: PluginManifest
	readonly #body: HTMLElement
	readonly #report: (error: unknown) => void
	readonly #sections: SectionRenderer
	#plugin: Plugin | null = null

	constructor(
		client: HostClient,
		platform: PlatformInfo,
		manifest: PluginManifest,
		body: HTMLElement,
		report: (error: unknown) => void,
	) {
		this.#manifest = manifest
		this.#report = report
		this.#body = body
		body.classList.add(platformClasses[platform.os])
		if (platform.formFactor !== "desktop") {
			body.classList.add("is-mobile", platform.formFactor === "phone" ? "is-phone" : "is-tablet")
		}
		this.#setTheme(platform.darkMode)
		setEventErrorReporter(report)
		Menu.$sink = (menu) => client.emit({ type: "menu-shown", menu })
		Notice.$sink = {
			shown: (id, text, duration) => client.emit({ type: "notice", id, text, duration }),
			hidden: (id) => client.emit({ type: "notice-hidden", id }),
		}
		this.#app = new App(client, platform, report)
		setCurrentApp(this.#app)
		installObsidianGlobals(this.#app)
		this.#sections = new SectionRenderer(this.#app, body)
	}

	async load(exports: unknown): Promise<void> {
		await ifPermitted(() => this.#app.vault.$files)
		const members = exports as { default?: unknown }
		const type = (members?.default ?? exports) as PluginClass
		if (typeof type !== "function") throw new Error("The bundle does not export a plugin class")
		const plugin = new type(this.#app, this.#manifest)
		if (!(plugin instanceof Plugin)) throw new Error("The exported class does not extend Plugin")
		nameApi(type.prototype, "Plugin")
		this.#plugin = plugin
		this.#app.plugins.$add(plugin)
	}

	async enable(): Promise<void> {
		const plugin = this.#loaded()
		await ifPermitted(() => this.#followHost())
		try {
			await plugin.load()
		} catch (error) {
			attribute(error)
			try {
				plugin.unload()
			} catch (cleanup) {
				this.#report(cleanup)
			}
			throw error
		}
		this.#app.workspace.$waitForFrame()
	}

	async #followHost(): Promise<void> {
		const { workspace } = this.#app
		await workspace.$showHostFile(workspace.$state().activeFile)
	}

	async openSettings(): Promise<{ node: number } | null> {
		const { setting } = this.#app
		const tab = setting.pluginTabs[0]
		if (!tab) return null
		setting.$show(tab)
		return { node: tab.containerEl.$id }
	}

	closeSettings(): void {
		this.#app.setting.$hide()
	}

	async disable(): Promise<void> {
		const plugin = this.#loaded()
		this.#app.setting.$hide()
		this.#sections.releaseAll()
		plugin.unload()
	}

	async openView(type: string, state: Record<string, unknown>): Promise<string> {
		const { workspace } = this.#app
		await workspace.$following
		if (!workspace.$creators.has(type)) throw new Error(`There is no view type "${type}"`)
		const leaf = workspace.getLeaf(true)
		await leaf.setViewState({ type, state, active: true })
		return leaf.id
	}

	renderSection(section: SectionToRender): Promise<RenderedSection> {
		return this.#sections.render(section)
	}

	releaseSection(id: number): void {
		this.#sections.release(id)
	}

	suggest(path: string): Promise<unknown> {
		return this.#app.workspace.$suggest(path)
	}

	chooseSuggestion(index: number, from: number, to: number): void {
		this.#app.workspace.$offer?.choose(index, from, to)
	}

	fileMenu(path: string): unknown {
		return this.#app.workspace.$fileMenu(path)
	}

	editorMenu(path: string): unknown {
		return this.#app.workspace.$editorMenu(path)
	}

	closeMenu(id: number, chosen: number | null): void {
		closeMenu(id, chosen)
	}

	unavailableCommands(): string[] {
		return this.#app.commands.$unavailable()
	}

	runCommand(id: string): boolean {
		return this.#app.commands.$choose(id)
	}

	async setSetting(): Promise<void> {
		throw new Error("Obsidian plugins draw their own settings")
	}

	replaceTexts(texts: readonly string[]): TextReplacement[][] {
		return texts.map(() => [])
	}

	findFolds(): FoundFolds {
		return { folds: [], next: null }
	}

	encodeProperty(type: string): EncodedProperty {
		throw new Error(`Unknown property type "${type}"`)
	}

	receive(message: HostMessage): void {
		const { vault, metadataCache, workspace, $editor } = this.#app
		switch (message.type) {
			case "vault":
				vault.$apply(message.change)
				return
			case "metadata":
				metadataCache.$invalidate(message.path)
				return
			case "active-file":
				this.#app.$watch(workspace.$showHostFile(message.path))
				return
			case "editor-changed":
				$editor.$refresh()
				if (message.edited) workspace.$editorChanged()
				return
			case "layout-ready":
				workspace.$layoutIsReady()
				if (message.isOpening) this.#app.$watch(this.#app.runOpeningBehavior())
				return
			case "link-opened": {
				const { action, parameters } = message
				this.#app.$watch(workspace.protocolHandlers.get(action)?.({ ...parameters, action }))
				return
			}
			case "leaf-focused":
				this.#app.$watch(workspace.$focusLeaf(message.id))
				return
			case "leaf-closed":
				workspace.getLeafById(message.id)?.detach()
				return
			case "theme":
				this.#app.$darkMode = message.darkMode
				this.#setTheme(message.darkMode)
				workspace.trigger("css-change")
				return
			case "viewport":
				workspace.trigger("resize")
		}
	}

	#loaded(): Plugin {
		if (!this.#plugin) throw new Error("The plugin is not loaded")
		return this.#plugin
	}

	#setTheme(darkMode: boolean): void {
		this.#body.classList.toggle("theme-dark", darkMode)
		this.#body.classList.toggle("theme-light", !darkMode)
	}
}
