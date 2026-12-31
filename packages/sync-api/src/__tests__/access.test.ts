import { describe, expect, it } from "vitest"
import { SyncError } from "../errors"
import { mapVaultOverview } from "../mappers"

const accessIn = (overview: object) =>
	mapVaultOverview({ vault: { id: "vault" }, ...overview }, "https://sync.invalid").myAccess

describe("vault access", () => {
	it("maps the levels this version knows", () => {
		const rules = [{ path: "team/", level: "none" }]

		expect(accessIn({ my_role: "editor", my_access: { base: "view", rules } })).toEqual({
			all: false,
			base: "view",
			rules,
		})
	})

	it("needs no level when everything is allowed", () => {
		expect(accessIn({ my_role: "owner", my_access: { all: true } })).toEqual({
			all: true,
			base: "edit",
			rules: [],
		})
	})

	it("falls back to the role when the server sends no access", () => {
		expect(accessIn({ my_role: "viewer" }).base).toBe("view")
		expect(accessIn({ my_role: "guest" }).base).toBe("none")
	})

	it.each([
		["an unknown base level", { my_role: "viewer", my_access: { base: "comment" } }],
		["a missing base level", { my_role: "viewer", my_access: { rules: [] } }],
		[
			"an unknown rule level",
			{ my_role: "viewer", my_access: { base: "view", rules: [{ path: "a/", level: "comment" }] } },
		],
		["an unknown role without access", { my_role: "commenter" }],
	])("rejects %s instead of reading it as no access", (_name, overview) => {
		expect(() => accessIn(overview)).toThrow(SyncError)
	})
})
