import { type HostClient, HostError } from "../client"
import type { HTMLElement } from "../dom/element"
import type { Event, KeyboardEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import { getCurrentDocument } from "../dom/node"
import { obsidianMembers } from "../generated/names"
import type { PlatformInfo, PluginManifest } from "../host"
import { missingApi, missingMemberTrap, nameApi, partialRecord, reportMissing } from "../missing"
import { Commands } from "./commands"
import { Component, Events } from "./component"
import { Editor } from "./editor"
import { EmbedRegistry } from "./embeds"
import { FileManager } from "./files"
import { HotkeyManager } from "./hotkeys"
import { setIconSource } from "./icons"
import { InternalPlugins } from "./internal-plugins"
import { Keymap, Scope } from "./keymap"
import { MetadataCache } from "./metadata"
import type { Plugin } from "./plugin"
import type { HoverPopover } from "./popups"
import { MetadataTypeManager } from "./properties"
import type { SettingTab } from "./settings"
import { createAdapter, DataAdapter, type TFile, Vault } from "./vault"
import { ViewRegistry, Workspace, WorkspaceItem } from "./workspace"

export class RenderContext {
	hoverPopover: HoverPopover | null = null
}

export class SecretStorage extends Events {
	readonly #client: HostClient
	/** A plugin takes these for missing, and could write its empty value over a good one. */
	readonly #unread = new Set<string>()

	constructor(client: HostClient) {
		super()
		this.#client = client
	}

	setSecret(id: string, secret: string): void {
		if (!secret && this.#unread.has(id)) {
			throw new Error(`The secret "${id}" could not be read before, so it is not deleted`)
		}
		this.#client.query({ type: "secret.set", id, secret })
		this.#unread.delete(id)
		this.trigger("change", id)
	}

	/** Many plugins ask when they start for a secret that they can do without. */
	getSecret(id: string): string | null {
		try {
			const secret = this.#client.query<string | null>({ type: "secret.get", id })
			this.#unread.delete(id)
			return secret
		} catch (error) {
			if (!(error instanceof HostError) || error.code !== "failed") throw error
			this.#unread.add(id)
			const text = `The secret "${id}" cannot be read: ${error.message}`
			this.#client.emit({ type: "console", level: "error", text })
			return null
		}
	}

	listSecrets(): string[] {
		return this.#client.query({ type: "secret.ids" })
	}
}

/** Undocumented, but plugins use it to find each other. Each plugin has a runtime of its own. */
class PluginRegistry {
	readonly plugins: Record<string, Plugin> = {}
	readonly manifests: Record<string, PluginManifest> = {}
	readonly #client: HostClient

	constructor(client: HostClient) {
		this.#client = client
	}

	get enabledPlugins(): Set<string> {
		return new Set(this.#client.query<string[]>({ type: "plugins.enabled" }))
	}

	getPlugin(id: string): Plugin | null {
		const plugin = this.plugins[id]
		if (!plugin && this.enabledPlugins.has(id)) reportMissing(`app.plugins.getPlugin("${id}")`)
		return plugin ?? null
	}

	$add(plugin: Plugin): void {
		const { id } = plugin.manifest
		this.plugins[id] = plugin
		this.manifests[id] = plugin.manifest
	}
}

export class SettingsModal {
	readonly containerEl = createHtml("div", "modal-container mod-settings") as HTMLElement
	readonly pluginTabs: SettingTab[] = []
	activeTab: SettingTab | null = null

	readonly #client: HostClient

	constructor(client: HostClient) {
		this.#client = client
	}

	get settingTabs(): SettingTab[] {
		reportMissing("app.setting.settingTabs (the settings of the application itself)")
		return []
	}

	/** The host draws the settings and opens them on this plugin's tab. */
	open(): void {
		this.#client.emit({ type: "settings-requested" })
	}

	openTabById(id: string): SettingTab | null {
		const tab = this.pluginTabs.find((other) => other.id === id)
		if (tab) this.open()
		else reportMissing(`app.setting.openTabById("${id}")`)
		return tab ?? null
	}

	close(): void {
		this.$hide()
	}

	$show(tab: SettingTab): void {
		this.$hide()
		this.activeTab = tab
		this.containerEl.replaceChildren(tab.containerEl)
		;(getCurrentDocument().body as HTMLElement).appendChild(this.containerEl)
		tab.$show()
	}

	$hide(): void {
		this.activeTab?.$close()
		this.activeTab = null
		this.containerEl.remove()
	}
}

/** Undocumented. The host keeps the folds of its editor to itself. */
class FoldManager {
	load(_file: TFile): null {
		reportMissing("app.foldManager.load")
		return null
	}

	save(_file: TFile, folds: unknown): void {
		if (folds) reportMissing("app.foldManager.save")
	}
}

const LOCAL_STORAGE_PREFIX = "app:"

export class App {
	readonly appId = "pitaya"
	readonly scope = new Scope()
	readonly keymap = new Keymap(this.scope)
	readonly vault: Vault
	readonly metadataCache: MetadataCache
	readonly workspace: Workspace
	readonly fileManager = new FileManager(this)
	readonly metadataTypeManager: MetadataTypeManager
	readonly embedRegistry = new EmbedRegistry()
	readonly foldManager = new FoldManager()
	readonly hotkeyManager: HotkeyManager
	readonly statusBar: { containerEl: HTMLElement }
	/** Undocumented. Empty, because the application draws its own bar. Only phones have one. */
	readonly mobileNavbar?: object
	readonly commands: Commands
	readonly plugins: PluginRegistry
	readonly internalPlugins = new InternalPlugins()
	readonly setting: SettingsModal
	readonly viewRegistry: ViewRegistry
	readonly secretStorage: SecretStorage
	readonly renderContext = new RenderContext()
	readonly isMobile: boolean
	readonly dom: { appContainerEl: HTMLElement; statusBarEl: HTMLElement }
	lastEvent: Event | null = null
	/** Undocumented, with the next one. Plugins replace it to open something when the vault opens. */
	runOpeningBehavior: () => Promise<void> = async () => {}
	showReleaseNotes: () => void = () => reportMissing("app.showReleaseNotes")
	readonly $client: HostClient
	readonly $editor: Editor
	readonly $platform: PlatformInfo
	readonly $report: (error: unknown) => void
	$darkMode: boolean

	constructor(client: HostClient, platform: PlatformInfo, report: (error: unknown) => void) {
		this.$client = client
		this.$report = report
		this.$darkMode = platform.darkMode
		this.isMobile = platform.formFactor !== "desktop"
		this.$platform = platform
		setIconSource(() => client.query({ type: "icons.names" }))
		this.vault = new Vault(client, createAdapter(client, platform))
		this.metadataCache = new MetadataCache(client, this.vault)
		this.metadataTypeManager = new MetadataTypeManager(this.metadataCache)
		this.commands = new Commands(this, client)
		this.hotkeyManager = new HotkeyManager(this.commands)
		this.plugins = new PluginRegistry(client)
		this.secretStorage = new SecretStorage(client)
		this.setting = new SettingsModal(client)
		this.$editor = new Editor(client)
		const document = getCurrentDocument()
		const container = createHtml("div", "app-container", undefined, document.body)
		const main = createHtml("div", "horizontal-main-container", undefined, container)
		this.workspace = new Workspace(this, client, main as HTMLElement)
		this.viewRegistry = new ViewRegistry(this.workspace)
		this.dom = {
			appContainerEl: container as HTMLElement,
			statusBarEl: createHtml("div", "status-bar", undefined, container) as HTMLElement,
		}
		this.statusBar = { containerEl: this.dom.statusBarEl }
		if (platform.formFactor === "phone") {
			this.mobileNavbar = partialRecord("app.mobileNavbar", {
				containerEl: createHtml("div", "mobile-navbar", undefined, container),
			})
		}
		document.addEventListener("keydown", (event) => this.keymap.$dispatch(event as KeyboardEvent))
	}

	get $mobile(): boolean {
		return this.isMobile
	}

	/** The names of Obsidian's two base themes. */
	getTheme(): "obsidian" | "moonstone" {
		return this.$darkMode ? "obsidian" : "moonstone"
	}

	isDarkMode(): boolean {
		return this.$darkMode
	}

	loadLocalStorage(key: string): unknown {
		const text = this.$client.query<string | null>({
			type: "storage.get",
			key: LOCAL_STORAGE_PREFIX + key,
		})
		return text === null ? null : JSON.parse(text)
	}

	saveLocalStorage(key: string, data: unknown): void {
		this.$client.query({
			type: "storage.set",
			key: LOCAL_STORAGE_PREFIX + key,
			value: data === null || data === undefined ? null : JSON.stringify(data),
		})
	}

	openWithDefaultApp(path: string): void {
		throw missingApi(`app.openWithDefaultApp("${path}")`)
	}

	/** Reports the failure of work that a plugin callback started. */
	$watch(work: unknown): void {
		if (work instanceof Promise) work.catch(this.$report)
	}

	/** Follows what the user started, and tells them when it fails. */
	$follow(name: string, work: unknown): void {
		if (work instanceof Promise) work.catch((error) => this.$tellFailure(name, error))
	}

	/** Runs what an item of the user interface does. */
	$answer(name: string, action: () => unknown): void {
		try {
			this.$follow(name, action())
		} catch (error) {
			this.$tellFailure(name, error)
		}
	}

	$tellFailure(name: string, error: unknown): void {
		this.$report(error)
		// Plugins reject without an error when the user closes a dialog of theirs.
		if (error instanceof Error) {
			this.$client.emit({ type: "command-failed", name, reason: error.message })
		}
	}
}

const singletons: [object, string][] = [
	[App.prototype, "app"],
	[Workspace.prototype, "app.workspace"],
	[Vault.prototype, "app.vault"],
	[MetadataCache.prototype, "app.metadataCache"],
	[FileManager.prototype, "app.fileManager"],
	[Commands.prototype, "app.commands"],
	[ViewRegistry.prototype, "app.viewRegistry"],
	[PluginRegistry.prototype, "app.plugins"],
	[InternalPlugins.prototype, "app.internalPlugins"],
	[SettingsModal.prototype, "app.setting"],
	[MetadataTypeManager.prototype, "app.metadataTypeManager"],
	[EmbedRegistry.prototype, "app.embedRegistry"],
	[FoldManager.prototype, "app.foldManager"],
	[HotkeyManager.prototype, "app.hotkeyManager"],
	[Keymap.prototype, "app.keymap"],
	[DataAdapter.prototype, "app.vault.adapter"],
	[Editor.prototype, "Editor"],
	[WorkspaceItem.prototype, "WorkspaceLeaf"],
]
for (const [prototype, name] of singletons) nameApi(prototype, name)

const knownMembers = new Set(obsidianMembers)
const hostOwned = new Set(singletons.map(([, name]) => name))
const trap = missingMemberTrap(
	(name, api) =>
		hostOwned.has(api) || api.startsWith("app.internalPlugins.") || knownMembers.has(name),
)
const roots = [
	App,
	Commands,
	Component,
	DataAdapter,
	Editor,
	EmbedRegistry,
	Events,
	FileManager,
	FoldManager,
	HotkeyManager,
	InternalPlugins,
	Keymap,
	PluginRegistry,
	SettingsModal,
	ViewRegistry,
]
for (const { prototype } of roots) Object.setPrototypeOf(prototype, trap)
