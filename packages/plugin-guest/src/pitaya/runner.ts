import type {
	MarkdownSemanticSurface,
	PluginContext,
	PluginDefinition,
	PluginImplementation,
} from "@pitaya.md/api"
import { PLUGIN_PERMISSIONS } from "@pitaya.md/api"
import type { HostClient } from "../client"
import type { HTMLElement } from "../dom/element"
import type {
	CommandInfo,
	EncodedProperty,
	FoundFolds,
	HostMessage,
	PluginManifest,
	TextReplacement,
	VaultChange,
} from "../host"
import { reportMissing } from "../missing"
import { setIconSource } from "../obsidian/icons"
import type { RenderedSection } from "../obsidian/sections"
import type { PluginRunner } from "../runner"
import { createContext, type Subscriptions } from "./context"
import { Folds } from "./folds"
import { InlineRules } from "./inline-rules"
import { firstOf } from "./limits"
import { SemanticRules } from "./semantic-rules"
import { StatusItems } from "./status-items"
import { PitayaViews } from "./views"

type Cleanup = () => void

const eventNames = {
	created: "create",
	modified: "modify",
	deleted: "delete",
	renamed: "rename",
} as const

const mostCallouts = 100
const mostFoldProviders = 20
const mostMenuItems = 50
const mostPropertyTypes = 50
const mostStatusItems = 10

const unsupportedMarkdown = ["preprocessors", "processors"] as const

const modifiers: Record<string, string> = {
	mod: "Mod",
	ctrl: "Ctrl",
	control: "Ctrl",
	cmd: "Meta",
	meta: "Meta",
	shift: "Shift",
	alt: "Alt",
	option: "Alt",
}

function toHotkeys(keys: string | undefined): CommandInfo["hotkeys"] {
	const parts = keys?.split("+") ?? []
	const key = parts.pop()
	if (!key) return []
	return [{ modifiers: parts.map((part) => modifiers[part.toLowerCase()] ?? part), key }]
}

function toFileEvent(change: VaultChange) {
	const type = eventNames[change.type]
	if (change.type === "deleted") return { type, path: change.path }
	if (change.type === "renamed") return { type, path: change.entry.path, oldPath: change.from }
	return { type, path: change.entry.path }
}

export class PitayaRunner implements PluginRunner {
	readonly #client: HostClient
	readonly #manifest: PluginManifest
	readonly #body: HTMLElement
	readonly #report: (error: unknown) => void
	readonly #cleanups = new Set<Cleanup>()
	readonly #subscriptions: Subscriptions = {
		vault: new Set(),
		activeFile: new Set(),
		theme: new Set(),
		bookmarks: new Set(),
	}
	readonly #settingListeners = new Map<string, Set<(value: unknown, previous: unknown) => void>>()
	#settings: Record<string, unknown> = {}
	#definition: PluginDefinition | null = null
	#inlineRules: InlineRules | null = null
	#semanticRules: SemanticRules | null = null
	#folds: Folds | null = null
	#views: PitayaViews | null = null
	#statusItems: StatusItems | null = null
	#context: PluginContext | null = null
	#implementation: Promise<PluginImplementation> | null = null

	constructor(
		client: HostClient,
		manifest: PluginManifest,
		body: HTMLElement,
		report: (error: unknown) => void,
	) {
		this.#client = client
		this.#manifest = manifest
		this.#body = body
		this.#report = report
	}

	async load(exports: unknown): Promise<void> {
		const definition = ((exports as { default?: unknown }).default ?? exports) as PluginDefinition
		if (!definition?.manifest?.id) {
			throw new Error("The bundle does not export a definePlugin(...) object as default")
		}
		if (definition.manifest.id !== this.#manifest.id) {
			throw new Error(
				`The bundle declares plugin "${definition.manifest.id}" instead of "${this.#manifest.id}"`,
			)
		}
		const known: readonly string[] = PLUGIN_PERMISSIONS
		const unknown = definition.manifest.permissions?.find((name) => !known.includes(name))
		if (unknown) throw new Error(`Unknown plugin permission "${unknown}"`)
		this.#definition = definition
	}

	async enable(): Promise<void> {
		const definition = this.#loaded()
		const saved = await this.#client.call<Record<string, unknown> | null>({ type: "settings.read" })
		for (const [key, setting] of Object.entries(definition.settings ?? {})) {
			this.#settings[key] = saved?.[key] ?? setting.default
		}
		setIconSource(() => this.#client.query({ type: "icons.names" }))
		const views = new PitayaViews({
			client: this.#client,
			definition,
			body: this.#body,
			context: () => this.#enabledContext(),
			activate: () => this.#activate(),
			report: this.#report,
		})
		this.#views = views
		this.#context = createContext(
			this.#client,
			definition.manifest,
			{
				values: this.#settings,
				set: (key, value) => this.setSetting(key, value),
				listen: (key, callback) => {
					const listeners = this.#settingListeners.get(key) ?? new Set()
					this.#settingListeners.set(key, listeners)
					listeners.add(callback)
					return () => listeners.delete(callback)
				},
			},
			this.#subscriptions,
			this.#cleanups,
			(commandId, payload) => {
				if (!definition.contributes?.commands?.some(({ id }) => id === commandId)) return false
				this.#runOwnCommand(commandId, payload)
				return true
			},
			views,
			this.#report,
		)
		const { contributes } = definition
		const callouts = contributes?.markdown?.callouts ?? []
		const menuItems = contributes?.contextMenuItems ?? []
		const statusItems = contributes?.statusBarItems ?? []
		const propertyTypes = contributes?.propertyTypes ?? []
		for (const { id, label, icon, defaultHotkey } of contributes?.commands ?? []) {
			this.#addCommand(id, label, icon, toHotkeys(defaultHotkey))
		}
		for (const { id, label, icon } of contributes?.sidebarItems ?? []) {
			this.#addCommand(`sidebar.${id}`, label, icon)
		}
		for (const name of unsupportedMarkdown) {
			if (contributes?.markdown?.[name]) {
				reportMissing(`definePlugin contributes.markdown.${name}`)
			}
		}
		this.#client.emit({
			type: "contributions",
			contributions: {
				settings: definition.settings ?? {},
				callouts: firstOf(callouts, mostCallouts, "callouts", this.#report),
				contextMenuItems: firstOf(menuItems, mostMenuItems, "menu items", this.#report),
				propertyTypes: firstOf(
					propertyTypes,
					mostPropertyTypes,
					"property types",
					this.#report,
				).map(({ type, baseType, displayName, icon }) => ({ type, baseType, displayName, icon })),
			},
		})
		this.#addTextRules()
		this.#addFolds()
		views.add()
		this.#statusItems = new StatusItems(
			this.#client,
			definition.manifest.id,
			firstOf(statusItems, mostStatusItems, "status bar items", this.#report),
			this.#settings,
			this.#body,
			(command) => this.#runOwnCommand(command, null),
		)
		if (definition.activation === "startup") await this.#activate()
	}

	async openSettings(): Promise<unknown> {
		const schema = this.#loaded().settings
		return schema ? { schema, values: this.#settings } : null
	}

	closeSettings(): void {}

	async disable(): Promise<void> {
		for (const cleanup of [...this.#cleanups].reverse()) {
			try {
				cleanup()
			} catch (error) {
				this.#report(error)
			}
		}
		this.#cleanups.clear()
		this.#views?.close()
		this.#views = null
		this.#statusItems?.close()
		this.#statusItems = null
		this.#implementation = null
		this.#context = null
	}

	async setSetting(key: string, value: unknown): Promise<void> {
		if (!(key in this.#settings)) throw new Error(`Unknown setting "${key}"`)
		const previous = this.#settings[key]
		if (Object.is(previous, value)) return
		this.#settings[key] = value
		await this.#client.call({ type: "settings.write", values: this.#settings })
		if (this.#inlineRules?.follow(key)) this.#textRulesChanged()
		this.#statusItems?.follow(this.#settings)
		for (const listener of this.#settingListeners.get(key) ?? []) listener(value, previous)
	}

	async openView(viewType: string): Promise<string> {
		if (!this.#views) throw new Error("The plugin is not enabled")
		return this.#views.open(viewType)
	}

	async renderSection(): Promise<RenderedSection> {
		throw new Error("Pitaya plugins do not process sections")
	}

	releaseSection(): void {}

	async suggest(): Promise<null> {
		return null
	}

	chooseSuggestion(): void {}

	fileMenu(): null {
		return null
	}

	editorMenu(): null {
		return null
	}

	closeMenu(): void {}

	unavailableCommands(): string[] {
		return []
	}

	/** The host knows a command by its id with the plugin before it, and an item of a menu names it alone. */
	async runCommand(name: string, payload: unknown): Promise<unknown> {
		const prefix = `${this.#manifest.id}:`
		const id = name.startsWith(prefix) ? name.slice(prefix.length) : name
		const item = this.#loaded().contributes?.sidebarItems?.find(
			(entry) => `sidebar.${entry.id}` === id,
		)
		if (item) {
			await this.openView(item.view)
			return true
		}
		const implementation = await this.#activate()
		const command = this.#loaded().contributes?.commands?.find((entry) => entry.id === id)
		const handler = implementation.commands?.[id] ?? command?.run
		if (!handler) throw new Error(`Unknown command "${id}"`)
		await handler(this.#enabledContext() as never, payload)
		return true
	}

	replaceTexts(texts: readonly string[], surface: MarkdownSemanticSurface): TextReplacement[][] {
		return texts.map((text) => [
			...(this.#inlineRules?.replacements(text, this.#settings) ?? []),
			...(this.#semanticRules?.replacements(text, surface) ?? []),
		])
	}

	findFolds(path: string, text: string, fromLine: number): FoundFolds {
		return this.#folds?.find(path, text, fromLine) ?? { folds: [], next: null }
	}

	encodeProperty(type: string, value: unknown): EncodedProperty {
		const declared = this.#loaded().contributes?.propertyTypes?.find((entry) => entry.type === type)
		if (!declared) throw new Error(`Unknown property type "${type}"`)
		const { valid, message } = declared.validate(value)
		if (!valid) return { invalid: message ?? "Invalid property value" }
		return { valid: declared.serialize(value) ?? null }
	}

	#runOwnCommand(id: string, payload: unknown): void {
		this.runCommand(id, payload).catch((error) => {
			this.#report(error)
			const command = this.#loaded().contributes?.commands?.find((entry) => entry.id === id)
			this.#client.emit({
				type: "command-failed",
				name: command?.label ?? id,
				reason: error instanceof Error ? error.message : String(error),
			})
		})
	}

	#addCommand(
		id: string,
		name: string,
		icon: string | undefined,
		hotkeys: CommandInfo["hotkeys"] = [],
	): void {
		this.#client.emit({
			type: "command-added",
			command: { id: `${this.#manifest.id}:${id}`, name, icon: icon ?? null, hotkeys },
		})
	}

	#addFolds(): void {
		const { contributes, manifest } = this.#loaded()
		const providers = contributes?.foldProviders ?? []
		if (providers.length === 0) return
		if (!manifest.permissions?.includes("vault:read")) {
			reportMissing("definePlugin contributes.foldProviders without vault:read")
			return
		}
		this.#folds = new Folds(
			firstOf(providers, mostFoldProviders, "fold providers", this.#report),
			this.#report,
		)
		this.#client.emit({ type: "folds-added" })
	}

	#addTextRules(): void {
		const { contributes, manifest } = this.#loaded()
		const { inline = [], semantic = [] } = contributes?.markdown ?? {}
		if (inline.length === 0 && semantic.length === 0) return
		if (!manifest.permissions?.includes("vault:read")) {
			reportMissing("definePlugin contributes.markdown.inline or semantic without vault:read")
			return
		}
		this.#inlineRules = new InlineRules(inline, this.#report)
		if (semantic.length > 0) this.#semanticRules = new SemanticRules(semantic, this.#report)
		this.#textRulesChanged()
	}

	#textRulesChanged(): void {
		const areOn = Boolean(this.#semanticRules || this.#inlineRules?.areOn(this.#settings))
		this.#client.emit({ type: "text-rules-changed", areOn })
	}

	receive(message: HostMessage): void {
		const { vault, activeFile, theme, bookmarks } = this.#subscriptions
		switch (message.type) {
			case "vault":
				this.#notify(vault, toFileEvent(message.change))
				return
			case "active-file":
				this.#notify(activeFile, message.path)
				return
			case "theme":
				this.#notify(theme, message.name)
				return
			case "bookmarks":
				this.#notify(bookmarks, message.bookmarks)
				return
			case "leaf-shown":
				this.#views?.leafShown(message.id)
				return
			case "leaf-closed":
				this.#views?.leafClosed(message.id)
		}
	}

	#notify<Value>(callbacks: Set<(value: Value) => void>, value: Value): void {
		for (const callback of [...callbacks]) {
			try {
				callback(value)
			} catch (error) {
				this.#report(error)
			}
		}
	}

	#activate(): Promise<PluginImplementation> {
		this.#implementation ??= this.#loadImplementation()
		return this.#implementation
	}

	async #loadImplementation(): Promise<PluginImplementation> {
		const definition = this.#loaded()
		const loaded = await definition.load?.()
		const implementation = (loaded && "default" in loaded ? loaded.default : loaded) ?? {}
		const context = this.#enabledContext()
		for (const activate of [definition.activate, implementation.activate]) {
			const result = await activate?.(context as never)
			if (typeof result === "function") this.#cleanups.add(result)
			else if (result) this.#cleanups.add(() => result.dispose())
		}
		return implementation
	}

	#loaded(): PluginDefinition {
		if (!this.#definition) throw new Error("The plugin is not loaded")
		return this.#definition
	}

	#enabledContext(): PluginContext {
		if (!this.#context) throw new Error("The plugin is not enabled")
		return this.#context
	}
}
