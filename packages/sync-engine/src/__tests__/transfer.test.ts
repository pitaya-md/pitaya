import { rmSync } from "node:fs"
import path from "node:path"
import { createDefaultSyncPreferences } from "@pitaya/platform/sync-rules"
import { ApiClient } from "@pitaya/sync-api"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { accessFor, READ_ONLY_ACCESS } from "../access"
import { concatBytes, utf8Decode, utf8Encode } from "../bytes"
import { getAllConflicts } from "../conflict"
import { HeldPaths } from "../heldPaths"
import { executeOp, runFullSync } from "../runner"
import { createTestVault, type TestVault } from "./testVault"

const BASE = "Title\nmiddle\nend\n"
const LOCAL = "Local\n=======\nmine\nmiddle\nend\n"
const REMOTE = "Remote\nmiddle\nend\nadded\n"
const BYTE_ORDER_MARK = Uint8Array.of(0xef, 0xbb, 0xbf)
const LATIN1 = concatBytes([utf8Encode("Title\ncaf"), Uint8Array.of(0xe9), utf8Encode("\nend\n")])
const MARKED =
	"<<<<<<< LOCAL\nLocal\n=======\nmine\n=======\nRemote\n>>>>>>> REMOTE\nmiddle\nend\nadded\n"

let vault: TestVault
const emit = vi.fn()
const text = (bytes: Uint8Array | null | undefined) => (bytes ? utf8Decode(bytes) : null)
const localText = async (path: string) => text(await vault.read(path))
const remoteText = (path: string) => text(vault.server.content(path))

type Content = string | Uint8Array

async function changeBothSides(path: string, base: Content, local: Content, remote: Content) {
	await vault.settle(path, base)
	await vault.write(path, local)
	vault.server.put(path, remote)
	await executeOp(vault.ctx, { type: "download", path, version: 2 }, emit)
}

beforeEach(() => {
	emit.mockClear()
	vault = createTestVault()
})
afterEach(() => vault.dispose())

describe("a conflict whose text contains a heading underline", () => {
	it("stays open with both sides in the file when the local version is chosen", async () => {
		await changeBothSides("note.md", BASE, LOCAL, REMOTE)
		expect(await localText("note.md")).toBe(MARKED)

		emit.mockClear()
		await executeOp(
			vault.ctx,
			{ type: "resolveConflict", path: "note.md", resolution: { type: "keep_local" } },
			emit,
		)

		expect(await localText("note.md")).toBe(MARKED)
		expect(remoteText("note.md")).toBe(REMOTE)
		expect(vault.ctx.db.getFileState("note.md")?.syncStatus).toBe("conflict")
		expect(emit).toHaveBeenCalledWith("sync-conflict", { path: "note.md" })
	})

	it("is resolved by keeping the local version after the markers are removed by hand", async () => {
		await changeBothSides("note.md", BASE, LOCAL, REMOTE)
		await vault.write("note.md", `${LOCAL}added\n`)

		await executeOp(
			vault.ctx,
			{ type: "resolveConflict", path: "note.md", resolution: { type: "keep_local" } },
			emit,
		)

		expect(remoteText("note.md")).toBe(`${LOCAL}added\n`)
		expect(vault.ctx.db.getFileState("note.md")?.syncStatus).toBe("synced")
	})

	it("is listed with the whole file, because the sides cannot be told apart", async () => {
		await changeBothSides("note.md", BASE, LOCAL, REMOTE)

		expect(await getAllConflicts(vault.ctx.db, vault.ctx.vaultPath)).toMatchObject([
			{ filePath: "note.md", localContent: MARKED, remoteContent: null },
		])
	})

	it("keeps the whole live version and the other remote changes for a collaboration leader", async () => {
		vault.ctx.collabRoles = new Map([["note.md", "leader"]])

		await changeBothSides("note.md", BASE, LOCAL, REMOTE)

		expect(await localText("note.md")).toBe(`${LOCAL}added\n`)
		expect(remoteText("note.md")).toBe(`${LOCAL}added\n`)
		expect(vault.ctx.db.getFileState("note.md")?.syncStatus).toBe("synced")
	})
})

describe("notes that are not plain UTF-8", () => {
	it("keep their byte-order mark through a merge", async () => {
		const marked = (content: string) => concatBytes([BYTE_ORDER_MARK, utf8Encode(content)])

		await changeBothSides("note.md", marked("a\nb\nc\n"), marked("x\nb\nc\n"), marked("a\nb\nz\n"))

		expect(await vault.read("note.md")).toEqual(marked("x\nb\nz\n"))
		expect(vault.server.content("note.md")).toEqual(marked("x\nb\nz\n"))
	})

	for (const [side, local, remote] of [
		["local", LATIN1, REMOTE],
		["remote", LOCAL, LATIN1],
	] as const) {
		it(`become a conflict without changing a byte when the ${side} version is unreadable`, async () => {
			const bytes = (content: Content) =>
				typeof content === "string" ? utf8Encode(content) : content

			await changeBothSides("note.md", BASE, local, remote)

			expect(await vault.read("note.md")).toEqual(bytes(local))
			expect(vault.server.content("note.md")).toEqual(bytes(remote))
			expect(vault.ctx.db.getFileState("note.md")?.syncStatus).toBe("conflict")

			await executeOp(
				vault.ctx,
				{
					type: "resolveConflict",
					path: "note.md",
					resolution: { type: "merged", content: "written from a lossy preview" },
				},
				emit,
			)
			expect(await vault.read("note.md")).toEqual(bytes(local))
			expect(vault.server.content("note.md")).toEqual(bytes(remote))

			await executeOp(
				vault.ctx,
				{ type: "resolveConflict", path: "note.md", resolution: { type: "keep_local" } },
				emit,
			)
			expect(await vault.read("note.md")).toEqual(bytes(local))
			expect(vault.server.content("note.md")).toEqual(bytes(local))
		})
	}
})

describe("the trace of a note whose versions are being erased", () => {
	const ERASED = "The versions of this file were removed.\n"
	const download = () =>
		executeOp(vault.ctx, { type: "download", path: "note.md", version: 2 }, emit)

	it("counts as a deletion and is never written", async () => {
		await vault.settle("note.md", BASE)
		vault.server.put("note.md", ERASED)
		await download()
		expect(await localText("note.md")).toBeNull()

		await download()
		expect(await localText("note.md")).toBeNull()
	})

	it("gives way to an edit that was not sent yet", async () => {
		await changeBothSides("note.md", BASE, LOCAL, ERASED)
		expect(await localText("note.md")).toBe(LOCAL)
		expect(remoteText("note.md")).toBe(LOCAL)

		vault.server.put("note.md", ERASED)
		await vault.write("note.md", BASE)
		await executeOp(vault.ctx, { type: "upload", path: "note.md" }, emit)
		expect(await localText("note.md")).toBe(BASE)
		expect(remoteText("note.md")).toBe(BASE)
	})

	it("leaves the edit of someone who may only read", async () => {
		vault.ctx.access = READ_ONLY_ACCESS
		await changeBothSides("note.md", BASE, LOCAL, ERASED)
		await download()
		expect(await localText("note.md")).toBe(LOCAL)
	})
})

describe("a note that leaves a folder with a rule", () => {
	const OLD = "Secret/Pay.md"
	const restrict = (...paths: string[]) => {
		const rules = paths.map((path) => ({ path, restricted: true, entries: [] }))
		vault.ctx.access = accessFor({ all: true, base: "edit", rules: [] }, rules)
		vault.ctx.carriedRules = new Set()
	}
	const move = async (from: string, to: string) => {
		await vault.write(to, (await vault.read(from)) ?? "")
		rmSync(path.join(vault.ctx.vaultPath, from))
	}
	const rename = (oldPath: string, newPath: string) =>
		executeOp(vault.ctx, { type: "renameRemote", oldPath, newPath }, emit)
	const fullSync = () => {
		const ctx = { ...vault.ctx, heldPaths: new HeldPaths(vault.ctx.db) }
		return runFullSync(ctx, createDefaultSyncPreferences(), "reconcile", emit)
	}

	beforeEach(async () => {
		vault.server.put(OLD, "private")
		await vault.settle(OLD, BASE)
		vault.server.put("Open/other.md", "other")
	})

	it("goes without its versions", async () => {
		restrict("Secret/")
		await move(OLD, "Open/Pay.md")
		await rename(OLD, "Open/Pay.md")
		expect(vault.server.versions("Open/Pay.md")).toBe(1)
		expect(vault.server.paths()).not.toContain(OLD)
	})

	it("is on the server at every moment, also when a request fails", async () => {
		for (const broken of ["POST /files", "DELETE /files"]) {
			restrict("Secret/")
			await move(OLD, "Open/Pay.md")
			vault.server.broken = broken
			await expect(rename(OLD, "Open/Pay.md")).rejects.toThrow()
			await fullSync().catch(() => {})
			expect(vault.server.paths()).toContain(OLD)

			vault.server.broken = null
			await fullSync()
			expect(vault.server.paths().sort()).toEqual(["Open/Pay.md", "Open/other.md"])
			await move("Open/Pay.md", OLD)
			await rename("Open/Pay.md", OLD)
		}
	})

	it("stays at its old path while the new one is in conflict", async () => {
		restrict("Secret/")
		await changeBothSides("Open/Pay.md", BASE, LOCAL, REMOTE)
		await move(OLD, "Open/Pay.md")
		await rename(OLD, "Open/Pay.md")
		expect(vault.server.paths()).toContain(OLD)
	})

	it("gives a name that differs in case only after the old name went", async () => {
		await move(OLD, "Secret/pay.md")
		const requests: string[] = []
		const { fetch } = vault.server
		vault.ctx.api = new ApiClient("https://sync.invalid", {
			fetch: (input, init) => {
				requests.push(`${init?.method} ${new URL(input).pathname.split("/").pop()}`)
				return fetch(input, init)
			},
		})
		await fullSync()
		const [deleted, uploaded] = ["DELETE files", "POST files"].map((it) => requests.indexOf(it))
		expect(deleted).toBeGreaterThan(-1)
		expect(uploaded).toBeGreaterThan(deleted ?? 0)
		expect(vault.server.paths()).toContain("Secret/pay.md")
	})

	it("keeps them where the rule goes along", async () => {
		restrict("Secret/", "Secret/Closed/", "Note/own.md")
		await vault.settle("Secret/Sub/two.md", BASE)
		await vault.settle("Note/own.md", BASE)
		await vault.settle("Secret/Closed/deep.md", BASE)
		for (const [from, to] of [
			[OLD, "Secret/Sub/Pay.md"],
			["Secret/Sub/Pay.md", "Private/Sub/Pay.md"],
			["Secret/Sub/two.md", "Private/Sub/two.md"],
			["Note/own.md", "Open/own.md"],
			["Secret/Closed/deep.md", "Open/Closed/deep.md"],
		] as const) {
			const before = vault.server.versions(from)
			await move(from, to)
			await rename(from, to)
			expect(vault.server.versions(to)).toBe(before)
		}
	})

	it("leaves them when it goes into a place inside that other people read", async () => {
		restrict("Secret/", "Secret/Shared/")
		await move(OLD, "Secret/Shared/Pay.md")
		await rename(OLD, "Secret/Shared/Pay.md")
		expect(vault.server.versions("Secret/Shared/Pay.md")).toBe(1)
	})

	it("asks for the rules when this device does not know them", async () => {
		vault.ctx.access = accessFor({ all: true, base: "edit", rules: [] })
		await move(OLD, "Open/Pay.md")
		vault.server.broken = "GET /overview"
		await expect(rename(OLD, "Open/Pay.md")).rejects.toThrow()
		expect(vault.server.paths()).toContain(OLD)
		vault.server.broken = null
		vault.server.overview = {
			...(vault.server.overview as object),
			access_rules: [{ path: "Secret/", restricted: true, entries: [] }],
		}
		await rename(OLD, "Open/Pay.md")
		expect(vault.server.versions("Open/Pay.md")).toBe(1)
	})
})

describe("a restricted note that trades names with an open one", () => {
	const [CLOSED, OPEN] = ["Secret/Pay.md", "Open/Pay.md"]
	const COMMENTS = [CLOSED, OPEN].map((note) => `.pitaya/comments/${note}.json`)
	const [SECRET, PUBLIC] = ["secret words", "public words"]
	const restrict = (...paths: string[]) => {
		const rules = paths.map((path) => ({ path, restricted: true, entries: [] }))
		vault.ctx.access = accessFor({ all: true, base: "edit", rules: [] }, rules)
	}
	const fullSync = () => {
		const ctx = { ...vault.ctx, heldPaths: new HeldPaths(vault.ctx.db) }
		return runFullSync(ctx, createDefaultSyncPreferences(), "reconcile", emit)
	}
	const trade = async () => {
		await vault.write(CLOSED, PUBLIC)
		await vault.write(OPEN, SECRET)
		await vault.write(COMMENTS[0] ?? "", `{"x":"${PUBLIC}"}`)
		await vault.write(COMMENTS[1] ?? "", `{"x":"${SECRET}"}`)
	}
	const expectNothingSent = () => {
		expect([remoteText(CLOSED), remoteText(OPEN)]).toEqual([SECRET, PUBLIC])
		expect(remoteText(COMMENTS[1] ?? "")).not.toContain(SECRET)
		expect(remoteText(COMMENTS[0] ?? "")).toContain(SECRET)
	}

	beforeEach(async () => {
		restrict("Secret/", ".pitaya/comments/Secret/")
		await vault.settle(CLOSED, SECRET)
		await vault.settle(OPEN, PUBLIC)
		await vault.settle(COMMENTS[0] ?? "", `{"x":"${SECRET}"}`)
		await vault.settle(COMMENTS[1] ?? "", `{"x":"${PUBLIC}"}`)
		await vault.settle("Open/other.md", BASE)
	})

	it("waits, while the rest of the vault syncs", async () => {
		await trade()
		await vault.write("Open/other.md", LOCAL)
		await fullSync()
		expectNothingSent()
		expect(remoteText("Open/other.md")).toBe(LOCAL)

		await executeOp(vault.ctx, { type: "renameRemote", oldPath: CLOSED, newPath: OPEN }, emit)
		await executeOp(vault.ctx, { type: "upload", path: OPEN }, emit)
		expectNothingSent()
	})

	it("waits with later changes, and when the server has a new text too", async () => {
		await trade()
		await vault.write(OPEN, `${SECRET} and more`)
		await fullSync()
		expectNothingSent()
		await vault.write(CLOSED, `${PUBLIC} and more`)
		await fullSync()
		vault.server.put(OPEN, `${PUBLIC} of somebody`)
		await fullSync()
		expect(remoteText(OPEN)).toBe(`${PUBLIC} of somebody`)
	})

	it("goes on when the restricted place opens", async () => {
		await trade()
		await fullSync()
		restrict("Elsewhere/")
		await fullSync()
		expect([remoteText(CLOSED), remoteText(OPEN)]).toEqual([PUBLIC, SECRET])
	})

	it("goes on when it is undone or a manager restricts the place", async () => {
		await trade()
		await fullSync()
		await vault.write(CLOSED, SECRET)
		await vault.write(OPEN, PUBLIC)
		await fullSync()
		await vault.write(OPEN, LOCAL)
		await fullSync()
		expect(remoteText(OPEN)).toBe(LOCAL)

		await vault.write(OPEN, PUBLIC)
		await fullSync()
		await trade()
		await fullSync()
		expect(remoteText(OPEN)).toBe(PUBLIC)
		restrict("Secret/", ".pitaya/comments/Secret/", "Open/", ".pitaya/comments/Open/")
		await fullSync()
		expect([remoteText(CLOSED), remoteText(OPEN)]).toEqual([PUBLIC, SECRET])
		expect(remoteText(COMMENTS[1] ?? "")).toContain(SECRET)
	})
})

describe("the comments of a restricted note", () => {
	const COMMENTS = ".pitaya/comments/Moved/a.md.json"
	const restrict = (...paths: string[]) => {
		vault.server.overview = {
			...(vault.server.overview as object),
			access_rules: paths.map((path) => ({ path, restricted: true, entries: [] })),
		}
	}
	const upload = async () => {
		vault.ctx = { ...vault.ctx }
		await executeOp(vault.ctx, { type: "upload", path: COMMENTS }, emit)
	}

	it("wait until they have its rule, or until the note is open", async () => {
		await vault.write(COMMENTS, "{}")
		for (const rules of [["Moved/", ".pitaya/comments/Moved/"], []]) {
			vault.server.remove(COMMENTS)
			vault.ctx.db.deleteFileState(COMMENTS)
			restrict("Moved/")
			await upload()
			expect(vault.server.paths()).not.toContain(COMMENTS)
			expect(await localText(COMMENTS)).toBe("{}")

			restrict(...rules)
			await upload()
			expect(remoteText(COMMENTS)).toBe("{}")
		}
	})
})

describe("a restricted folder that got another name while no engine ran", () => {
	const settled = { "Secret/a.md": "one", "Secret/Sub/b.md": "two", "Open/c.md": BASE }
	const restrict = (...paths: string[]) => {
		const rules = paths.map((path) => ({ path, restricted: true, entries: [] }))
		vault.ctx.access = accessFor({ all: true, base: "edit", rules: [] }, rules)
		vault.ctx.carriedRules = new Set()
	}
	const move = async (from: string, to: string, content?: string) => {
		await vault.write(to, content ?? (await vault.read(from)) ?? "")
		rmSync(path.join(vault.ctx.vaultPath, from))
	}
	const requests: string[] = []
	const fullSync = () => {
		const ctx = { ...vault.ctx, heldPaths: new HeldPaths(vault.ctx.db) }
		return runFullSync(ctx, createDefaultSyncPreferences(), "reconcile", emit)
	}
	const moveFolder = async () => {
		await move("Secret/a.md", "Moved/a.md")
		await move("Secret/Sub/b.md", "Moved/Sub/b.md", "two, changed")
		await vault.write("Moved/new.md", "three")
	}

	beforeEach(async () => {
		restrict("Secret/")
		for (const [note, content] of Object.entries(settled)) await vault.settle(note, content)
		requests.length = 0
		const { fetch } = vault.server
		vault.ctx.api = new ApiClient("https://sync.invalid", {
			fetch: (input, init) => {
				requests.push(`${init?.method} ${new URL(input).pathname.split("/").pop()}`)
				return fetch(input, init)
			},
		})
	})

	it("takes its rule along before anything new goes into it", async () => {
		await moveFolder()
		await fullSync()
		const sent = requests.filter((it) => it.startsWith("POST") && !it.endsWith("batch"))
		expect(sent).toEqual(["POST rename", "POST rename", "POST files", "POST files"])
		expect(vault.server.paths().sort()).toEqual([
			"Moved/Sub/b.md",
			"Moved/a.md",
			"Moved/new.md",
			"Open/c.md",
		])
		expect(remoteText("Moved/Sub/b.md")).toBe("two, changed")
	})

	it("waits with everything in it until the server hears of the name", async () => {
		await moveFolder()
		await vault.write("Open/c.md", LOCAL)
		vault.server.broken = "POST /files/rename"
		await expect(fullSync()).rejects.toThrow()
		for (const note of ["Moved/a.md", "Moved/Sub/b.md", "Moved/new.md"]) {
			await executeOp(vault.ctx, { type: "upload", path: note }, emit)
		}
		await executeOp(vault.ctx, { type: "deleteRemote", path: "Secret/a.md" }, emit)
		expect(vault.server.paths().sort()).toEqual(Object.keys(settled).sort())
		expect(remoteText("Open/c.md")).toBe(LOCAL)

		vault.server.broken = null
		await fullSync()
		expect(remoteText("Moved/new.md")).toBe("three")
		expect(vault.server.paths()).not.toContain("Secret/a.md")
	})

	it("takes the rule of a single note along", async () => {
		restrict("Open/c.md")
		await move("Open/c.md", "Elsewhere/d.md")
		await fullSync()
		expect(requests).toContain("POST rename")
		expect(remoteText("Elsewhere/d.md")).toBe(BASE)
	})

	it("takes the rule of a note that also changed along", async () => {
		restrict("Open/c.md")
		await move("Open/c.md", "Elsewhere/c.md", "all new")
		await fullSync()
		const sent = requests.filter((it) => it.startsWith("POST") && !it.endsWith("batch"))
		expect(sent).toEqual(["POST rename", "POST files"])
		expect(remoteText("Elsewhere/c.md")).toBe("all new")
	})

	it("waits while several files can be the restricted note", async () => {
		restrict("Open/c.md")
		await move("Open/c.md", "Elsewhere/c.md", "all new")
		await vault.write("Other/c.md", "another")
		await vault.write("Other/free.md", "free")
		await vault.write(".pitaya/comments/Elsewhere/c.md.json", '{"x":"all new"}')
		await vault.write(".pitaya/comments/Other/c.md.json", '{"x":"another"}')
		await fullSync()
		expect(vault.server.paths().sort()).toEqual([
			"Open/c.md",
			"Other/free.md",
			"Secret/Sub/b.md",
			"Secret/a.md",
		])

		await move("Other/c.md", "Other/d.md")
		await fullSync()
		expect(requests).toContain("POST rename")
		expect(remoteText("Elsewhere/c.md")).toBe("all new")
		expect(remoteText("Other/d.md")).toBe("another")
		expect(vault.server.paths()).not.toContain("Open/c.md")
	})

	it("lets a note go alone into an open folder, without its versions", async () => {
		await vault.settle("Secret/a.md", "one more")
		await move("Secret/a.md", "Open/a.md")
		await fullSync()
		expect(requests).not.toContain("POST rename")
		expect(vault.server.versions("Open/a.md")).toBe(1)
		expect(vault.server.paths()).not.toContain("Secret/a.md")
	})

	it("sends nothing after the person lost access to it", async () => {
		await move("Secret/a.md", "Moved/a.md")
		vault.ctx.access = accessFor({
			all: false,
			base: "edit",
			rules: [{ path: "Secret/", level: "none" }],
		})
		for (const note of ["Secret/a.md", "Secret/Sub/b.md"]) vault.server.remove(note)
		await fullSync()
		await fullSync()
		expect(vault.server.paths()).toEqual(["Open/c.md"])
	})
})
