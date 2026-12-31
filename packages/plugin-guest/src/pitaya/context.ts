import type {
	BookmarkEntry,
	Disposable,
	FileEntry,
	PluginContext,
	PluginManifest,
	PluginNotification,
	PluginNotificationPermissionState,
	PluginNotificationResult,
	TagEntry,
	VaultFileEvent,
	WorkspaceOpenOptions,
} from "@pitaya.md/api"
import type { HostClient } from "../client"
import { HostError } from "../client"
import type { EditorState, EventTopic, VaultEntry, WorkspaceState } from "../host"
import { missingApi } from "../missing"
import { getFrontMatterInfo, parseYaml } from "../obsidian/metadata"
import { fileName } from "../obsidian/paths"
import type { PitayaViews } from "./views"

export interface Subscriptions {
	vault: Set<(event: VaultFileEvent) => void>
	activeFile: Set<(path: string | null) => void>
	theme: Set<(name: string) => void>
	bookmarks: Set<(bookmarks: BookmarkEntry[]) => void>
}

export interface ContextSettings {
	values: Record<string, unknown>
	set(key: string, value: unknown): Promise<void>
	listen(key: string, callback: (value: unknown, previous: unknown) => void): () => void
}

function openTarget(options: WorkspaceOpenOptions = {}) {
	return { target: options.target ?? "active", newTab: options.newTab ?? false } as const
}

function toFileEntry(entry: VaultEntry): FileEntry {
	return {
		path: entry.path,
		name: fileName(entry.path),
		isDir: entry.kind === "folder",
		size: entry.size,
		mtime: entry.mtime,
	}
}

async function orNull<Value>(work: Promise<Value>): Promise<Value | null> {
	try {
		return await work
	} catch (error) {
		if (error instanceof HostError && error.code === "not-found") return null
		throw error
	}
}

/** The published API answers a missing notification permission with a value instead of an error. */
async function permitted<Value>(work: Promise<Value>, refused: Value): Promise<Value> {
	try {
		return await work
	} catch (error) {
		if (error instanceof HostError && error.code === "permission-denied") return refused
		throw error
	}
}

const inlineTag = /(?:^|\s)#([\p{L}\p{N}_][\p{L}\p{N}_/-]*)/gu

function tagsIn(content: string, frontmatter: Record<string, unknown> | null): string[] {
	const declared = frontmatter?.tags
	const tags = new Set<string>()
	if (Array.isArray(declared)) for (const tag of declared) tags.add(`${tag}`)
	else if (typeof declared === "string") {
		for (const tag of declared.split(/[,\s]+/).filter(Boolean)) tags.add(tag)
	}
	for (const [, tag] of content.matchAll(inlineTag)) if (tag) tags.add(tag)
	return [...tags]
}

function frontmatterOf(content: string): Record<string, unknown> | null {
	const info = getFrontMatterInfo(content)
	return info.exists ? (parseYaml(info.frontmatter) as Record<string, unknown> | null) : null
}

/** Checks nothing: the host refuses every call that the plugin has no permission for. */
export function createContext(
	client: HostClient,
	manifest: PluginManifest,
	settings: ContextSettings,
	subscriptions: Subscriptions,
	cleanups: Set<() => void>,
	execute: (commandId: string, payload: unknown) => boolean,
	views: PitayaViews,
	report: (error: unknown) => void,
): PluginContext {
	const background = (work: Promise<unknown>) => void work.catch(report)

	function track(dispose: () => void): Disposable {
		cleanups.add(dispose)
		return {
			dispose() {
				cleanups.delete(dispose)
				dispose()
			},
		}
	}

	function subscribe<Callback>(
		topic: EventTopic,
		callbacks: Set<Callback>,
		callback: Callback,
	): Disposable {
		client.query({ type: "events.subscribe", topic })
		callbacks.add(callback)
		return track(() => callbacks.delete(callback))
	}

	const readEditor = () => client.query<EditorState | null>({ type: "editor.state" })

	const insert = (text: string, replaceSelection: boolean): void => {
		client.query({ type: "editor.insert", text, replaceSelection })
	}

	const notifications: PluginContext["notifications"] = {
		isSupported: () => manifest.permissions?.includes("notifications") ?? false,
		getPermission: () =>
			permitted(
				client.call<PluginNotificationPermissionState>({ type: "notification.permission" }),
				"unsupported",
			),
		send: (notification: PluginNotification) =>
			permitted(
				client.call<PluginNotificationResult>({
					type: "notification.send",
					notification: { ...notification },
				}),
				{ delivered: false, reason: "missing-capability" },
			),
	}
	const bookmarks = () => client.query<BookmarkEntry[]>({ type: "bookmarks.list" })
	const setBookmark = (path: string, bookmarked: boolean | null) =>
		client.call<BookmarkEntry | null>({ type: "bookmarks.set", path, bookmarked })

	const context: PluginContext = {
		manifest,
		settings: {
			get: (key) => settings.values[key] as never,
			set: (key, value) => settings.set(key, value),
			getAll: () => ({ ...settings.values }) as never,
			onChange: (key, callback) => track(settings.listen(key, callback as never)),
		},
		commands: { execute: (commandId, payload) => execute(commandId, payload) },
		ui: {
			openModal: (viewId, options) => views.openModal(viewId, options),
			closeModal: (instanceId) => views.closeModal(instanceId),
			showNotice(message) {
				background(notifications.send({ title: manifest.name, body: message }))
			},
		},
		workspace: {
			openFile: (path, options) =>
				background(client.call({ type: "workspace.open-file", path, ...openTarget(options) })),
			openView(viewId, options) {
				// The host refuses this without the permission that opening a view needs too.
				client.query<WorkspaceState>({ type: "workspace.state" })
				views.open(viewId, openTarget(options).target)
			},
			openMarkdownTab: ({ title, content }, options) =>
				background(
					client.call({
						type: "workspace.open-markdown",
						title,
						content,
						...openTarget(options),
					}),
				),
			getOpenFiles: () => client.query<WorkspaceState>({ type: "workspace.state" }).openFiles,
			onActiveFileChange: (callback) =>
				subscribe("active-file", subscriptions.activeFile, callback),
		},
		vault: {
			getVaultPath() {
				throw missingApi("ctx.vault.getVaultPath")
			},
			readFile: (path) => client.call<string>({ type: "vault.read", path }),
			writeFile: (path, text) =>
				client.call({
					type: "vault.write",
					path,
					text,
					mode: "upsert",
					times: { ctime: null, mtime: null },
				}),
			deleteFile: (path) => client.call({ type: "vault.delete", path, to: "nowhere" }),
			listFiles: async (path = "/") =>
				(await client.call<VaultEntry[]>({ type: "vault.list", path })).map(toFileEntry),
			exists: async (path) =>
				(await client.call<VaultEntry | null>({ type: "vault.stat", path })) !== null,
			onFileEvent: (callback) => subscribe("vault", subscriptions.vault, callback),
		},
		editor: {
			getActiveFilePath: () => readEditor()?.path ?? null,
			getActiveFileContent: () => readEditor()?.text ?? null,
			insertAtCursor: (text) => insert(text, false),
			replaceSelection: (text) => insert(text, true),
		},
		metadata: {
			async getFrontmatter(path) {
				const content = await orNull(client.call<string>({ type: "vault.read", path }))
				return content === null ? null : frontmatterOf(content)
			},
			async getTags(path) {
				const content = await orNull(client.call<string>({ type: "vault.read", path }))
				return content === null ? [] : tagsIn(content, frontmatterOf(content))
			},
			getAllTags() {
				const counts = client.query<Record<string, number>>({ type: "metadata.tags" })
				return Object.entries(counts).map(
					([tag, count]): TagEntry => ({ tag: tag.replace(/^#/, ""), count }),
				)
			},
		},
		data: {
			read: (name) => client.call<string | null>({ type: "data.read", name }),
			write: (name, text) => client.call({ type: "data.write", name, text }),
			delete: (name) => client.call({ type: "data.delete", name }),
			getDataPath: () => `.pitaya/plugins/${manifest.id}/data`,
		},
		theme: {
			getActiveThemeName: () => client.query<string>({ type: "theme.name" }),
			onThemeChange: (callback) => subscribe("theme", subscriptions.theme, callback),
		},
		bookmarks: {
			list: bookmarks,
			add: (path) => setBookmark(path, true),
			remove: async (path) => void (await setBookmark(path, false)),
			async toggle(path, force) {
				const bookmark = await setBookmark(path, force ?? null)
				return { bookmarked: bookmark !== null, bookmark }
			},
			isBookmarked: (path) => bookmarks().some((entry) => entry.path === path),
			onChange: (callback) => subscribe("bookmarks", subscriptions.bookmarks, callback),
		},
		notifications,
	}
	return context
}
