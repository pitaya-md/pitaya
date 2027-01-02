import { describe, expect, it } from "vitest"

import {
	normalizeRecentCommandIds,
	pushRecentCommandId,
	RECENT_COMMAND_LIMIT,
} from "@/commands/recentCommands"

describe("recent commands", () => {
	it("moves a repeated command to the front and caps the list", () => {
		const ids = Array.from({ length: RECENT_COMMAND_LIMIT }, (_, index) => `command.${index}`)
		expect(pushRecentCommandId(ids, "command.4").slice(0, 2)).toEqual(["command.4", "command.0"])
		const pushed = pushRecentCommandId(ids, "command.new")
		expect(pushed).toHaveLength(RECENT_COMMAND_LIMIT)
		expect(pushed[0]).toBe("command.new")
		expect(pushed).not.toContain(`command.${RECENT_COMMAND_LIMIT - 1}`)
	})

	it("normalizes persisted values from the workspace file", () => {
		expect(normalizeRecentCommandIds(undefined)).toEqual([])
		expect(normalizeRecentCommandIds("file.new")).toEqual([])
		expect(normalizeRecentCommandIds(["file.new", 3, "", "file.new", "app.settings"])).toEqual([
			"file.new",
			"app.settings",
		])
	})
})
