import { getPlatform } from "@pitaya/platform"
import { resetStateFiles } from "@pitaya/platform/state-file"
import { onVaultSchemaChange } from "@pitaya/properties"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { noteCache } from "../../noteCache"
import {
	createDefaultSyncPreferences,
	shouldIgnoreSyncPath,
	useSyncStore,
} from "../../stores/syncStore"
import { useVaultStore } from "../../stores/vaultStore"

function mockPlatform({
	readFile = vi.fn().mockResolvedValue(""),
	writeFile = vi.fn().mockResolvedValue(undefined),
	setPreferences = vi.fn().mockResolvedValue(undefined),
} = {}) {
	vi.mocked(getPlatform).mockReturnValue({
		fs: {
			readFile,
			atomicWriteFile: writeFile,
		},
		sync: {
			setPreferences,
		},
	} as never)

	return { readFile, writeFile, setPreferences }
}

beforeEach(() => {
	useSyncStore.setState({
		syncPreferences: createDefaultSyncPreferences(),
		error: null,
	})
	useVaultStore.setState({
		vault: null,
		files: [],
	})
	vi.clearAllMocks()
	resetStateFiles()
})

describe("syncStore preferences", () => {
	it("loads older sync preferences with ignoreImages defaulting to false", async () => {
		mockPlatform({
			readFile: vi.fn().mockResolvedValue(
				JSON.stringify({
					preferences: {
						syncSettings: true,
						excludedPaths: ["private/"],
					},
				}),
			),
		})

		await useSyncStore.getState().loadSyncPreferences("/vault")

		expect(useSyncStore.getState().syncPreferences).toEqual({
			...createDefaultSyncPreferences(),
			syncSettings: true,
			ignoreImages: false,
			syncBookmarks: false,
			excludedPaths: ["private/"],
		})
	})

	it("persists ignoreImages updates and sends them to the sync engine", async () => {
		const { writeFile, setPreferences } = mockPlatform()
		useVaultStore.setState({
			vault: {
				uuid: "vault-id",
				path: "/vault",
				name: "Vault",
				fileCount: 0,
			},
		})

		await useSyncStore.getState().updateSyncPreference("ignoreImages", true)

		expect(writeFile).toHaveBeenCalledWith("/vault/.pitaya/sync.json", expect.any(String))
		expect(JSON.parse(writeFile.mock.calls[0][1]).preferences).toEqual(
			expect.objectContaining({ ignoreImages: true }),
		)
		expect(setPreferences).toHaveBeenCalledWith(expect.objectContaining({ ignoreImages: true }))
	})

	it("recognizes image paths when ignoreImages is enabled", () => {
		const preferences = {
			...createDefaultSyncPreferences(),
			ignoreImages: true,
		}

		expect(shouldIgnoreSyncPath("attachments/photo.WEBP", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("attachments/photo.md", preferences)).toBe(false)
	})

	it("syncs the property schema while keeping property UI state local", () => {
		const preferences = createDefaultSyncPreferences()
		expect(shouldIgnoreSyncPath(".pitaya/schema/properties.json", preferences)).toBe(false)
		expect(shouldIgnoreSyncPath(".pitaya/ui-state.json", preferences)).toBe(true)
	})

	it("keeps bookmarks local unless bookmark sync is enabled", () => {
		const preferences = createDefaultSyncPreferences()

		expect(preferences.syncBookmarks).toBe(false)
		expect(shouldIgnoreSyncPath(".pitaya/bookmarks.json", preferences)).toBe(true)
		expect(
			shouldIgnoreSyncPath(".pitaya/bookmarks.json", {
				...preferences,
				syncBookmarks: true,
			}),
		).toBe(false)
	})

	it("persists bookmark sync updates and sends them to the sync engine", async () => {
		const { writeFile, setPreferences } = mockPlatform()
		useVaultStore.setState({
			vault: {
				uuid: "vault-id",
				path: "/vault",
				name: "Vault",
				fileCount: 0,
			},
		})

		await useSyncStore.getState().updateSyncPreference("syncBookmarks", true)

		expect(JSON.parse(writeFile.mock.calls[0][1]).preferences).toEqual(
			expect.objectContaining({ syncBookmarks: true }),
		)
		expect(setPreferences).toHaveBeenCalledWith(expect.objectContaining({ syncBookmarks: true }))
	})

	it("matches gitignore-style excluded path patterns", () => {
		const preferences = {
			...createDefaultSyncPreferences(),
			excludedPaths: ["node_modules/", "*.log", "docs/**/*.tmp", "dist/", "!dist/keep.md"],
		}

		expect(shouldIgnoreSyncPath("node_modules/package.json", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("packages/app/node_modules/cache.bin", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("logs/debug.log", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("docs/drafts/one.tmp", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("dist/app.js", preferences)).toBe(true)
		expect(shouldIgnoreSyncPath("dist/keep.md", preferences)).toBe(false)
		expect(shouldIgnoreSyncPath("src/node_modules.md", preferences)).toBe(false)
	})

	it("follows the engine from the start until it stops", async () => {
		const listeners: Record<string, (sent: unknown) => void> = {}
		const listen = (name: string) => (callback: (sent: never) => void) => {
			listeners[name] = callback as (sent: unknown) => void
			return vi.fn()
		}
		const setUnsavedNotes = vi.fn().mockResolvedValue(undefined)
		vi.mocked(getPlatform).mockReturnValue({
			fs: { readFile: vi.fn().mockResolvedValue("") },
			sync: {
				onStatus: listen("status"),
				onConflicts: listen("conflicts"),
				onActivity: listen("activity"),
				onSaveRequest: listen("save"),
				onPreferences: listen("preferences"),
				setUnsavedNotes,
				start: vi.fn().mockResolvedValue(undefined),
				stop: vi.fn().mockResolvedValue(undefined),
			},
		} as never)
		useVaultStore.setState({
			vault: { uuid: "vault-id", path: "/vault", name: "Vault", fileCount: 1 },
		})
		const schemaListener = vi.fn()
		const unsubscribeSchema = onVaultSchemaChange("/vault", schemaListener)
		const status = {
			phase: "syncing",
			problem: null,
			pending: 3,
			done: 1,
			isFull: false,
			waiting: [],
			lastSynced: null,
			access: null,
		}

		await useSyncStore.getState().startSync("remote", "/vault", "https://sync.test")
		noteCache.primeClean("/vault/note.md", "text", "hash")
		noteCache.write("/vault/note.md", "typed")
		expect(setUnsavedNotes).toHaveBeenLastCalledWith(["/vault/note.md"])
		noteCache.forget("/vault/note.md")
		expect(setUnsavedNotes).toHaveBeenLastCalledWith([])

		listeners.status?.(status)
		expect(useSyncStore.getState()).toMatchObject({
			engineState: "syncing",
			initialSyncProgress: { total: 4, completed: 1 },
		})
		listeners.status?.({ ...status, phase: "upToDate", pending: 0, lastSynced: 5 })
		listeners.conflicts?.(["note.md"])
		expect(useSyncStore.getState()).toMatchObject({
			engineState: "live",
			lastSyncedAt: 5,
			initialSyncComplete: true,
			conflicts: ["note.md"],
		})
		const problem = { kind: "waitingForKey", reason: "Nobody gave the key yet." }
		listeners.status?.({ ...status, phase: "interrupted", problem })
		expect(useSyncStore.getState()).toMatchObject({ vekRequired: true, error: null })
		listeners.status?.({ ...status, phase: "upToDate", isFull: true })
		expect(useSyncStore.getState()).toMatchObject({ engineState: "live", limit: "space" })
		const refused = { kind: "planRequired", reason: "A plan is needed." }
		listeners.status?.({ ...status, phase: "interrupted", problem: refused })
		expect(useSyncStore.getState()).toMatchObject({ engineState: "denied", limit: "plan" })
		listeners.status?.({
			...status,
			phase: "interrupted",
			problem: { kind: "noAccess", reason: "No access." },
		})
		expect(useSyncStore.getState()).toMatchObject({
			engineState: "denied",
			error: "No access.",
			limit: null,
		})

		listeners.activity?.({
			at: 1,
			kind: "downloaded",
			path: ".pitaya/schema/properties.json",
			isProblem: false,
			text: "Downloaded .pitaya/schema/properties.json",
		})
		await vi.waitFor(() => expect(schemaListener).toHaveBeenCalledTimes(1))
		unsubscribeSchema()

		await useSyncStore.getState().stopSync()
		expect(useSyncStore.getState()).toMatchObject({ engineState: "idle", conflicts: [] })
	})
})
