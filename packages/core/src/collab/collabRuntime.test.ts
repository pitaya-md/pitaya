import { CollabNoteDocument } from "@pitaya/collab"
import type { CollabChannelEvent } from "@pitaya/platform"
import { afterEach, expect, it, vi } from "vitest"

const keepNoteVersion = vi.hoisted(() => vi.fn(async () => {}))
const rooms = vi.hoisted((): ((event: CollabChannelEvent) => void)[] => [])

vi.mock("@pitaya/platform", () => ({
	getPlatform: () => ({
		fs: {
			readFileSnapshot: async () => ({
				content: "before",
				hash: "hash",
				metadata: { createdAt: 1, modifiedAt: 2 },
			}),
			keepNoteVersion,
		},
		collab: {
			availability: async () => "ready",
			open: async (_vault: string, _room: string, onEvent: (event: CollabChannelEvent) => void) => {
				rooms.push(onEvent)
				return { send: () => {}, compact: () => {}, close: () => {} }
			},
			setFileSyncRole: async () => {},
			connectionHeard: async () => {},
		},
	}),
}))

import { noteCache } from "../noteCache"
import { useAuthStore } from "../stores/authStore"
import { useRemoteVaultStore } from "../stores/remoteVaultStore"
import { useVaultStore } from "../stores/vaultStore"
import { retainCollabNote, startCollabRuntime } from "./collabRuntime"

const NOTE = "/vault/note.md"
const SELF = { clientId: "a", userId: "u", displayName: "Ada", avatarUrl: null, canWrite: true }
const PEER = { ...SELF, clientId: "b", userId: "v", displayName: "Bia" }

afterEach(() => noteCache.clear())

it("keeps in the history the unsynced text that a live session replaces", async () => {
	useVaultStore.setState({ vault: { path: "/vault", name: "vault" } } as never)
	useRemoteVaultStore.setState({
		linkedVaultId: "id",
		syncConfig: { enabled: true, offlineMode: false },
	} as never)
	useAuthStore.setState({ user: { userId: "u", displayName: "Ada", email: "" } } as never)
	const theirs = new CollabNoteDocument()
	let payload = new Uint8Array()
	theirs.doc.on("update", (update: Uint8Array) => {
		payload = new Uint8Array(update)
	})
	theirs.seed({ frontmatter: "", body: "theirs" })

	await noteCache.read(NOTE)
	noteCache.write(NOTE, "mine")
	const stop = startCollabRuntime()
	const release = retainCollabNote(NOTE)
	await vi.waitFor(() => expect(rooms).toHaveLength(1))
	rooms[0]({ type: "welcome", welcome: { clientId: "a", upTo: 0, self: SELF, peers: [PEER] } })
	rooms[0]({ type: "frame", op: 2, sender: "b", payload })
	rooms[0]({ type: "synced" })

	expect(keepNoteVersion).toHaveBeenCalledExactlyOnceWith(NOTE, "mine", "external")
	await vi.waitFor(() => expect(noteCache.getEntry(NOTE)?.content).toBe("theirs"))
	release()
	stop()
})
