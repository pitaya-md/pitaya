import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { utf8Decode } from "../bytes"
import { SyncEngine } from "../engine"
import { createTestVault, type TestVault } from "./testVault"

const UNKNOWN_LEVEL = {
	vault: { id: "vault" },
	my_role: "commenter",
	my_access: { all: false, base: "comment", rules: [] },
}

let vault: TestVault
let engine: SyncEngine
const emit = vi.fn()

const logged = () =>
	emit.mock.calls.filter(([name]) => name === "sync-log").map(([, { message }]) => message)
const text = async (path: string) => {
	const content = await vault.read(path)
	return content && utf8Decode(content)
}

async function startEngine(): Promise<void> {
	emit.mockClear()
	engine.dispatch({
		type: "start",
		vaultId: "vault",
		vaultPath: vault.ctx.vaultPath,
		serverUrl: "https://sync.invalid",
		requiresEntitlement: false,
		userId: "user",
	})
	await vi.waitFor(() => expect(logged()).toContain("Initial sync completed successfully"))
}

beforeEach(async () => {
	vault = createTestVault()
	vi.stubGlobal("fetch", vault.server.fetch)
	engine = new SyncEngine({
		emit,
		deviceId: () => "device",
		tokens: { getAccessToken: async () => null, refreshAccessToken: async () => null },
		loadVek: async () => vault.ctx.vek,
	})
	await vault.settle("clean.md", "clean\n")
	await vault.settle("hidden.md", "hidden\n")
	vault.server.remove("hidden.md")
	await vault.settle("edited.md", "before\n")
	await vault.write("edited.md", "after\n")
	vault.server.overview = UNKNOWN_LEVEL
})

afterEach(async () => {
	await engine.handleRequest({ method: "shutdown", args: {} } as never)
	vault.dispose()
	vi.unstubAllGlobals()
})

describe("a vault whose access level this version does not know", () => {
	it("keeps syncing with the last known access", async () => {
		vault.ctx.db.setMeta(
			"lastEffectiveAccess",
			JSON.stringify({ all: false, base: "edit", rules: [] }),
		)

		await startEngine()

		expect(await text("clean.md")).toBe("clean\n")
		expect(await text("hidden.md")).toBe("hidden\n")
		expect(await text("edited.md")).toBe("after\n")
		expect(utf8Decode(vault.server.content("edited.md") as Uint8Array)).toBe("after\n")
	})

	it.each([
		["no known access", null],
		["a stored level it does not know either", { all: false, base: "comment", rules: [] }],
	])("neither removes nor overwrites or uploads files with %s", async (_name, stored) => {
		if (stored) vault.ctx.db.setMeta("lastEffectiveAccess", JSON.stringify(stored))

		await startEngine()

		expect(await text("clean.md")).toBe("clean\n")
		expect(await text("hidden.md")).toBe("hidden\n")
		expect(await text("edited.md")).toBe("after\n")
		expect(utf8Decode(vault.server.content("edited.md") as Uint8Array)).toBe("before\n")
		expect(vault.server.paths()).toEqual(["clean.md", "edited.md"])
	})

	it("applies what it held back once the access is known", async () => {
		await startEngine()
		vault.server.overview = { ...UNKNOWN_LEVEL, my_access: { all: true } }

		await startEngine()

		expect(await text("hidden.md")).toBeNull()
		expect(utf8Decode(vault.server.content("edited.md") as Uint8Array)).toBe("after\n")
	})
})
