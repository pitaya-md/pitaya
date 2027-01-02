import { describe, expect, it } from "vitest"

import { formatLastSyncedAt, SYNC_STATUS_PRESENTATION } from "@/sync/presentation"

describe("sync settings presentation", () => {
	it("defines a label and tone for every engine state", () => {
		expect(Object.keys(SYNC_STATUS_PRESENTATION)).toEqual([
			"idle",
			"connecting",
			"syncing",
			"live",
			"offline",
			"denied",
		])
		expect(SYNC_STATUS_PRESENTATION.live).toEqual({ label: "Synced", tone: "success" })
		expect(SYNC_STATUS_PRESENTATION.denied).toEqual({
			label: "Access denied",
			tone: "error",
		})
	})

	it("formats relative sync timestamps with an injected clock", () => {
		const now = new Date("2026-06-14T12:00:00.000Z").getTime()
		expect(formatLastSyncedAt(null, () => now)).toBe("Not synced yet")
		expect(formatLastSyncedAt(now - 30_000, () => now)).toBe("Just now")
		expect(formatLastSyncedAt(now - 60_000, () => now)).toBe("1 minute ago")
		expect(formatLastSyncedAt(now - 120 * 60_000, () => now)).toBe("2 hours ago")
	})
})
