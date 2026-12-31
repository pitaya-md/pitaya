import { rename } from "node:fs/promises"
import path from "node:path"
import { createDefaultSyncPreferences } from "@pitaya/platform/sync-rules"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { accessFor } from "../access"
import { utf8Decode } from "../bytes"
import { HeldPaths } from "../heldPaths"
import { executeOp, runFullSync } from "../runner"
import { createTestVault, type TestVault } from "./testVault"

const PAY = "closed/pay.md"
const TYPED = "secret\ntyped\n"

let vault: TestVault
const emit = vi.fn()
const localText = async (file: string) => {
	const content = await vault.read(file)
	return content && utf8Decode(content)
}

/** The rules as the server reports them to someone who is not in them. */
function close(...paths: string[]) {
	const access = {
		all: false,
		base: "edit" as const,
		rules: paths.map((closed) => ({ path: closed, level: "none" as const })),
	}
	vault.server.overview = { vault: { id: "vault" }, my_role: "editor", my_access: access }
	return accessFor(access)
}

const sync = () => {
	const ctx = { ...vault.ctx, heldPaths: new HeldPaths(vault.ctx.db) }
	return runFullSync(ctx, createDefaultSyncPreferences(), "reconcile", emit)
}
const upload = (file: string) => executeOp(vault.ctx, { type: "upload", path: file }, emit)

beforeEach(async () => {
	vault = createTestVault()
	await vault.settle(PAY, "secret\n")
	await vault.write(PAY, TYPED)
})
afterEach(() => vault.dispose())

describe("changed text of a note that the person may no longer read", () => {
	it("stays on the device when its path opens after the note moved away", async () => {
		vault.ctx.access = close(PAY)
		await sync()
		vault.server.move(PAY, "elsewhere.md")
		vault.ctx.access = close("elsewhere.md")
		await sync()
		await upload(PAY)
		await vault.write(PAY, `${TYPED}more\n`)
		await upload(PAY)

		expect(await localText(PAY)).toBe(`${TYPED}more\n`)
		expect(vault.server.paths()).toEqual(["elsewhere.md"])

		await vault.write("open/pay.md", `${TYPED}more\n`)
		await upload("open/pay.md")
		await sync()
		expect(vault.server.paths()).toEqual(["elsewhere.md"])
	})

	it.each([
		["a full sync", sync],
		["an upload", () => upload(PAY)],
		["the event of the move", () => executeOp(vault.ctx, { type: "delete", path: PAY }, emit)],
	])("stays on the device when the move is first seen by %s", async (_name, run) => {
		vault.server.move(PAY, "elsewhere.md")
		close("elsewhere.md")
		await run()
		await sync()

		expect(await localText(PAY)).toBe(TYPED)
		expect(vault.server.paths()).toEqual(["elsewhere.md"])
	})

	it("syncs again when the person gets the note back", async () => {
		vault.ctx.access = close(PAY)
		await sync()
		vault.ctx.access = close()
		await sync()

		const kept = await localText(PAY)
		expect(kept).toContain("typed")
		await vault.write(PAY, "settled\n")
		await executeOp(
			vault.ctx,
			{ type: "resolveConflict", path: PAY, resolution: { type: "keep_local" } },
			emit,
		)
		expect(utf8Decode(vault.server.content(PAY) as Uint8Array)).toBe("settled\n")
	})

	it("does not delete what the server has there when the copy is deleted", async () => {
		vault.ctx.access = close(PAY)
		await sync()
		vault.ctx.access = close()
		await rename(path.join(vault.ctx.vaultPath, PAY), path.join(vault.ctx.vaultPath, "gone"))
		await executeOp(vault.ctx, { type: "deleteRemote", path: PAY }, emit)

		expect(vault.server.paths()).toEqual([PAY])
	})
})
