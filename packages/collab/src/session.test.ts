import type { Collab, CollabChannelEvent } from "@pitaya/platform"
import { afterEach, expect, it, vi } from "vitest"
import { LONGEST_SILENCE_MS } from "./constants"
import { CollabNoteDocument } from "./document"
import { CollabSession } from "./session"

const SELF = { clientId: "a", userId: "u", displayName: "Ada", avatarUrl: null, canWrite: true }

afterEach(() => vi.useRealTimers())

it("reconnects after a silence, and tells only while it leads that the connection lives", async () => {
	vi.useFakeTimers()
	const rooms: ((event: CollabChannelEvent) => void)[] = []
	const closed = vi.fn()
	const heard = vi.fn(async () => {})
	const collab: Collab = {
		availability: async () => "ready",
		open: async (_vault, _room, onEvent) => {
			rooms.push(onEvent)
			return { send: () => {}, compact: () => {}, close: closed }
		},
		setFileSyncRole: async () => {},
		connectionHeard: heard,
	}
	const session = new CollabSession({
		collab,
		vaultId: "vault",
		roomPath: "note.md",
		noteDocument: new CollabNoteDocument(),
		user: { id: "u", name: "Ada", avatarUrl: null },
		readLocalParts: () => ({ frontmatter: "", body: "one" }),
		hasUnsyncedLocalChanges: () => false,
		takeSnapshot: () => {},
	})
	session.start()
	await vi.advanceTimersByTimeAsync(0)
	rooms[0]({ type: "welcome", welcome: { clientId: "a", upTo: 0, self: SELF, peers: [] } })
	rooms[0]({ type: "synced" })
	expect(session.getSnapshot().role).toBe("leader")
	expect(heard).not.toHaveBeenCalled()

	await vi.advanceTimersByTimeAsync(LONGEST_SILENCE_MS - 1)
	rooms[0]({ type: "ping" })
	expect(heard).toHaveBeenCalledExactlyOnceWith("vault", "note.md")
	await vi.advanceTimersByTimeAsync(LONGEST_SILENCE_MS - 1)
	expect(session.getSnapshot().role).toBe("leader")

	await vi.advanceTimersByTimeAsync(1)
	expect(closed).toHaveBeenCalledOnce()
	expect(session.getSnapshot().role).toBe("follower")
	await vi.advanceTimersByTimeAsync(2_000)
	expect(rooms).toHaveLength(2)
	session.dispose()
})
