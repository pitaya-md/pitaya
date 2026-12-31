import { hashBytes } from "@pitaya/platform/hash"
import { createDefaultSyncPreferences } from "@pitaya/platform/sync-rules"
import { configureSyncRuntime, SyncEngine, utf8Decode } from "@pitaya/sync-engine"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { fsApi } from "../fs"
import { mobileSyncRuntime } from "../syncRuntime"
import { vaultApi } from "../vault"
import { createInternalVaultRoot } from "../vaultRoots"
import { readDisk, removeFromDisk, resetDisk, writeDisk } from "./memoryFileSystem"

interface TestDatabase {
	exec(sql: string): void
	prepare(sql: string): { all(...params: (string | number | null)[]): unknown[] }
}

const databases = vi.hoisted(() => new Map<string, TestDatabase>())

vi.mock("expo-file-system", () => import("./memoryFileSystem"))
vi.mock("expo-crypto", () => ({
	getRandomValues: (bytes: Uint8Array<ArrayBuffer>) => crypto.getRandomValues(bytes),
	randomUUID: () => crypto.randomUUID(),
}))
vi.mock("react-native", () => ({ Platform: { OS: "android" } }))
vi.mock("../../../modules/pitaya-native", () => ({ PitayaNative: null }))
vi.mock("../../../modules/pitaya-core", () => ({ PitayaCore: null }))
vi.mock("expo-sqlite", async () => {
	const { DatabaseSync } = await vi.importActual<{
		DatabaseSync: new (path: string) => TestDatabase
	}>("node:sqlite")
	return {
		openDatabaseSync: (name: string) => {
			const database = databases.get(name) ?? new DatabaseSync(":memory:")
			databases.set(name, database)
			return {
				execSync: (sql: string) => database.exec(sql),
				prepareSync: (sql: string) => {
					const statement = database.prepare(sql)
					return {
						executeSync: (params: (string | number | null)[]) => {
							const rows = statement.all(...params)
							return { getAllSync: () => rows, getFirstSync: () => rows[0] ?? null }
						},
					}
				},
				closeSync: () => undefined,
			}
		},
	}
})

const NFC = "ação.md"
const NFD = NFC.normalize("NFD")
const FOLDER_NFD = "coleção".normalize("NFD")
const VEK = new Uint8Array(32).fill(7)

let disk: string
let vault: string

beforeEach(() => {
	databases.clear()
	vi.spyOn(console, "warn").mockImplementation(() => undefined)
})

afterEach(() => {
	vi.useRealTimers()
	vi.unstubAllGlobals()
	vi.restoreAllMocks()
})

let vaultCount = 0

async function openVault(options: { normalizationInsensitive: boolean }): Promise<void> {
	resetDisk(options)
	const name = `Vault ${++vaultCount}`
	vault = await createInternalVaultRoot(name)
	disk = `/document/Pitaya/Vaults/${name}`
}

function notesOnDisk(): Record<string, string> {
	return Object.fromEntries(
		Object.entries(readDisk(disk)).filter(([path]) => !path.startsWith(".pitaya/")),
	)
}

describe.each([
	{ disk: "a disk that keeps both spellings (Android)", normalizationInsensitive: false },
	{ disk: "a disk that treats spellings as one (iOS)", normalizationInsensitive: true },
])("decomposed names on $disk", ({ normalizationInsensitive }) => {
	beforeEach(() => openVault({ normalizationInsensitive }))

	it("lists, scans and opens the note under its NFC path", async () => {
		writeDisk(`${disk}/${FOLDER_NFD}/${NFD}`, "text")
		const folder = `${vault}/${FOLDER_NFD.normalize("NFC")}`

		const scanned = await vaultApi.scanVault(vault)
		expect(scanned.map((file) => [file.path, file.name])).toEqual([
			[folder, "coleção"],
			[`${folder}/${NFC}`, NFC],
		])
		expect((await fsApi.listDir(folder)).map((file) => file.path)).toEqual([`${folder}/${NFC}`])
		expect(await fsApi.readFile(`${folder}/${NFC}`)).toBe("text")
		expect(await fsApi.readFile(`${vault}/${FOLDER_NFD}/${NFD}`)).toBe("text")
	})

	it("saves into the existing file instead of creating a second one", async () => {
		writeDisk(`${disk}/${NFD}`, "old")

		await fsApi.writeFile(`${vault}/${NFC}`, "new")

		expect(notesOnDisk()).toEqual({ [NFD]: "new" })
	})

	it("creates new notes with NFC names", async () => {
		await fsApi.writeFile(`${vault}/${NFD}`, "text")

		expect(notesOnDisk()).toEqual({ [NFC]: "text" })
	})

	it("renames and deletes the file on disk", async () => {
		writeDisk(`${disk}/${NFD}`, "text")

		await fsApi.renameFile(`${vault}/${NFC}`, `${vault}/other.md`)
		expect(notesOnDisk()).toEqual({ "other.md": "text" })

		writeDisk(`${disk}/${NFD}`, "text")
		await fsApi.deleteFile(`${vault}/${NFC}`)
		expect(notesOnDisk()).toEqual({ "other.md": "text" })
	})

	it("gives sync the same path and content", async () => {
		writeDisk(`${disk}/${FOLDER_NFD}/${NFD}`, "text")
		const { fs } = mobileSyncRuntime
		const folder = `${vault}/coleção`

		expect((await fs.readdir(vault)).map((entry) => entry.name)).toContain("coleção")
		expect((await fs.readdir(folder)).map((entry) => entry.name)).toEqual([NFC])
		expect(utf8Decode(await fs.readFile(`${folder}/${NFC}`))).toBe("text")
		expect((await fs.stat(`${folder}/${NFC}`)).size).toBe(4)
		await expect(fs.stat(`${folder}/não.md`)).rejects.toMatchObject({ code: "ENOENT" })
	})
})

it("shows the NFC file when the disk holds both spellings", async () => {
	await openVault({ normalizationInsensitive: false })
	writeDisk(`${disk}/${NFD}`, "decomposed")
	writeDisk(`${disk}/${NFC}`, "composed")

	expect((await vaultApi.scanVault(vault)).map((file) => file.path)).toEqual([`${vault}/${NFC}`])
	expect(await fsApi.readFile(`${vault}/${NFC}`)).toBe("composed")
	expect(utf8Decode(await mobileSyncRuntime.fs.readFile(`${vault}/${NFC}`))).toBe("composed")
	expect(notesOnDisk()).toEqual({ [NFD]: "decomposed", [NFC]: "composed" })
	expect(console.warn).toHaveBeenCalled()
})

function seal(content: Uint8Array): Uint8Array<ArrayBuffer> {
	const nonce = new Uint8Array(12)
	const { ciphertext, tag } = mobileSyncRuntime.crypto.aes256GcmEncrypt(VEK, nonce, content)
	return Uint8Array.from([...nonce, ...ciphertext, ...tag])
}

interface ServerFile {
	content: string
	version: number
}

function createServer(initial: Record<string, string>) {
	const files = new Map<string, ServerFile>(
		Object.entries(initial).map(([path, content]) => [path, { content, version: 1 }]),
	)
	const requests: string[] = []
	let events: ReadableStreamDefaultController<Uint8Array> | null = null
	let eventId = 0
	const text = new TextEncoder()
	const info = (path: string, file: ServerFile) => ({
		file_path: path,
		checksum: hashBytes(text.encode(file.content)),
		version: file.version,
	})
	const frame = (path: string) => {
		const file = files.get(path)
		const body = file ? seal(text.encode(file.content)) : new Uint8Array()
		const header = text.encode(
			JSON.stringify({ path, version: file?.version ?? 0, status: file ? "ok" : "not_found" }),
		)
		const bytes = new Uint8Array(12 + header.length + body.length)
		const view = new DataView(bytes.buffer)
		view.setUint32(0, header.length)
		bytes.set(header, 4)
		view.setBigUint64(4 + header.length, BigInt(body.length))
		bytes.set(body, 12 + header.length)
		return bytes
	}
	const respond = (method: string, url: URL, init: RequestInit): Response => {
		const route = url.pathname.replace("/sync/v1/vaults/remote", "")
		const path = url.searchParams.get("path") ?? ""
		if (route.endsWith("/overview")) return Response.json({ my_role: "editor", vault: {} })
		if (route === "/files/list") {
			return Response.json(
				[...files].map(([filePath, file]) => info(filePath, file)),
				{ headers: { "X-Latest-Event-ID": String(eventId) } },
			)
		}
		if (route === "/changes") return Response.json([])
		if (route === "/events") {
			return new Response(
				new ReadableStream({
					start: (controller) => {
						events = controller
					},
				}),
			)
		}
		if (route === "/files/batch") {
			const { items } = JSON.parse(init.body as string) as { items: { path: string }[] }
			for (const item of items) requests.push(`download ${item.path}`)
			return new Response(new Blob(items.map((item) => frame(item.path))))
		}
		const file = files.get(path)
		if (route === "/files/info") {
			return file ? Response.json(info(path, file)) : new Response(null, { status: 404 })
		}
		if (route === "/files" && method === "GET") {
			requests.push(`download ${path}`)
			if (!file) return new Response(null, { status: 404 })
			return new Response(seal(text.encode(file.content)) as BodyInit, {
				headers: { "X-File-Version": String(file.version) },
			})
		}
		if (route === "/files" && method === "DELETE") {
			requests.push(`delete ${path}`)
			files.delete(path)
			return new Response(null, { status: 204 })
		}
		if (route === "/files" && method === "POST") {
			const target = decodeURIComponent((init.headers as Record<string, string>)["X-File-Path"])
			requests.push(`upload ${target}`)
			const version = (files.get(target)?.version ?? 0) + 1
			files.set(target, { content: "uploaded", version })
			return Response.json({ version })
		}
		return new Response(null, { status: 404 })
	}
	vi.stubGlobal("fetch", async (input: string, init: RequestInit = {}) =>
		respond(init.method ?? "GET", new URL(input), init),
	)
	return {
		requests,
		rename(oldPath: string, newPath: string) {
			const file = files.get(oldPath)
			if (!file) throw new Error(`Missing ${oldPath}`)
			files.delete(oldPath)
			files.set(newPath, { ...file, version: file.version + 1 })
			this.announce("file_renamed", { file_path: newPath, old_path: oldPath })
		},
		announce(type: string, payload: { file_path: string; old_path?: string }) {
			const data = JSON.stringify({
				...payload,
				version: files.get(payload.file_path)?.version ?? 1,
				actor_id: "someone",
				device_id: "elsewhere",
			})
			events?.enqueue(text.encode(`id: ${++eventId}\nevent: ${type}\ndata: ${data}\n\n`))
		},
	}
}

describe("sync", () => {
	let engine: SyncEngine
	let logs: string[]

	beforeEach(async () => {
		vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] })
		configureSyncRuntime(mobileSyncRuntime)
		await openVault({ normalizationInsensitive: false })
	})

	afterEach(() => engine.shutdown())

	async function startSync(): Promise<void> {
		logs = []
		engine = new SyncEngine({
			deviceId: () => "this-device",
			emit: (event, payload) => {
				if (event === "sync-log") logs.push((payload as { message: string }).message)
			},
			loadVek: async () => VEK,
			tokens: { getAccessToken: async () => "token", refreshAccessToken: async () => null },
		})
		engine.dispatch({ type: "updateSyncPreferences", preferences: createDefaultSyncPreferences() })
		engine.dispatch({
			type: "start",
			vaultId: "remote",
			vaultPath: vault,
			serverUrl: "https://sync.test",
			requiresEntitlement: false,
		})
		await vi.waitFor(() => expect(logs).toContain("Sync state: live"))
	}

	async function uploadControlNote(
		server: ReturnType<typeof createServer>,
		name: string,
	): Promise<void> {
		writeDisk(`${disk}/${name}`, name)
		engine.dispatch({ type: "forceSyncFile", path: `${vault}/${name}` })
		await vi.waitFor(() => expect(server.requests).toContain(`upload ${name}`))
	}

	it("uploads a decomposed file once, under its NFC path", async () => {
		writeDisk(`${disk}/${NFD}`, "text")
		const server = createServer({})

		await startSync()

		expect(server.requests).toEqual([`upload ${NFC}`])
	})

	it("recognises the note another device already uploaded as NFC", async () => {
		writeDisk(`${disk}/${NFD}`, "same")
		const server = createServer({ [NFC]: "same" })

		await startSync()

		expect(server.requests).toEqual([])
		expect(notesOnDisk()).toEqual({ [NFD]: "same" })
	})

	it("downloads into one file when only the disk name is decomposed", async () => {
		writeDisk(`${disk}/${NFD}`, "same")
		const server = createServer({ [NFC]: "same" })
		await startSync()
		await engine.shutdown()

		const updated = createServer({ [NFC]: "from another device" })
		await startSync()

		expect(updated.requests).toEqual([`download ${NFC}`])
		expect(server.requests).toEqual([])
		expect(Object.values(notesOnDisk())).toEqual(["from another device"])
	})

	it("never uploads, deletes or downloads a note the server stores decomposed", async () => {
		writeDisk(`${disk}/${NFD}`, "local")
		const server = createServer({ [NFD]: "remote", ["não.md".normalize("NFD")]: "remote only" })
		await startSync()

		engine.dispatch({ type: "forceSyncFile", path: `${vault}/${NFC}` })
		await uploadControlNote(server, "control.md")
		removeFromDisk(`${disk}/${NFD}`)
		removeFromDisk(`${disk}/control.md`)
		engine.dispatch({ type: "localFileDeleted", path: `${vault}/${NFC}` })
		engine.dispatch({ type: "localFileDeleted", path: `${vault}/control.md` })
		await vi.waitFor(async () => {
			await vi.advanceTimersByTimeAsync(1_000)
			expect(server.requests).toContain("delete control.md")
		})

		expect(server.requests).toEqual(["upload control.md", "delete control.md"])
		expect(logs).toContain(`${NFD} not synced: the server stores its name in decomposed Unicode`)
	})

	it("syncs the note again once the server renames it to NFC", async () => {
		writeDisk(`${disk}/${NFD}`, "text")
		const server = createServer({ [NFD]: "text" })
		await startSync()
		expect(server.requests).toEqual([])

		server.rename(NFD, NFC)
		await vi.waitFor(() => expect(server.requests).toEqual([`download ${NFC}`]))
		writeDisk(`${disk}/${NFD}`, "edited")
		engine.dispatch({ type: "forceSyncFile", path: `${vault}/${NFC}` })

		await vi.waitFor(() => expect(server.requests).toEqual([`download ${NFC}`, `upload ${NFC}`]))
		expect(notesOnDisk()).toEqual({ [NFD]: "edited" })
	})

	it("uploads the new name when a held note is renamed on this device", async () => {
		writeDisk(`${disk}/${NFC}`, "text")
		createServer({ [NFC]: "text" })
		await startSync()
		await engine.shutdown()
		const server = createServer({ [NFD]: "text" })
		await startSync()

		removeFromDisk(`${disk}/${NFC}`)
		writeDisk(`${disk}/renamed.md`, "text")
		engine.dispatch({ type: "localFileDeleted", path: `${vault}/${NFC}` })
		engine.dispatch({ type: "localFileChanged", path: `${vault}/renamed.md` })
		await vi.waitFor(async () => {
			await vi.advanceTimersByTimeAsync(1_000)
			expect(server.requests).toEqual(["upload renamed.md"])
		})
	})

	it("holds a path that another device creates decomposed while running", async () => {
		const server = createServer({})
		await startSync()

		server.announce("file_created", { file_path: NFD })
		await vi.waitFor(() =>
			expect(logs).toContain(`${NFD} not synced: the server stores its name in decomposed Unicode`),
		)
		writeDisk(`${disk}/${NFC}`, "local")
		engine.dispatch({ type: "forceSyncFile", path: `${vault}/${NFC}` })
		await uploadControlNote(server, "control.md")

		expect(server.requests).toEqual(["upload control.md"])
	})
})
