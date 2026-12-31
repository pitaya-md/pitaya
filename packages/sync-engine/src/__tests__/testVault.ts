import { randomUUID } from "node:crypto"
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs"
import * as fs from "node:fs/promises"
import { tmpdir } from "node:os"
import path from "node:path"
import { DatabaseSync } from "node:sqlite"
import type { CryptoPrimitives } from "@pitaya/platform"
import { hashBytes } from "@pitaya/platform/hash"
import { ApiClient } from "@pitaya/sync-api"
import { FULL_ACCESS } from "../access"
import { concatBytes, utf8Encode } from "../bytes"
import { encrypt } from "../crypto"
import { SyncDb } from "../db"
import { configureSyncRuntime, type SqlDatabase, type SyncRuntime } from "../runtime"
import type { SyncContext } from "../transfer"

const VEK = new Uint8Array(32)

const plainCrypto = {
	randomBytes: (length: number) => new Uint8Array(length),
	aes256GcmEncrypt: (_key: Uint8Array, _nonce: Uint8Array, plaintext: Uint8Array) => ({
		ciphertext: plaintext,
		tag: new Uint8Array(16),
	}),
	aes256GcmDecrypt: (_key: Uint8Array, _nonce: Uint8Array, ciphertext: Uint8Array) => ciphertext,
} as unknown as CryptoPrimitives

export const testRuntime: SyncRuntime = {
	crypto: plainCrypto,
	fs: {
		readFile: async (file) => new Uint8Array(await fs.readFile(file)),
		writeFile: (file, content) => fs.writeFile(file, content),
		stat: fs.stat,
		lstat: fs.lstat,
		readdir: (directory) => fs.readdir(directory, { withFileTypes: true }),
		mkdir: async (directory) => void (await fs.mkdir(directory, { recursive: true })),
		mkdirSync: (directory) => void mkdirSync(directory, { recursive: true }),
		rename: fs.rename,
		rm: (file) => fs.rm(file, { force: true }),
		existsSync,
	},
	path,
	openDatabase: (file) => new DatabaseSync(file) as unknown as SqlDatabase,
	randomUUID,
}

export function batchFrame(header: object, body: Uint8Array): Uint8Array {
	const headerBytes = utf8Encode(JSON.stringify(header))
	const lengths = new DataView(new ArrayBuffer(12))
	lengths.setUint32(0, headerBytes.length)
	lengths.setBigUint64(4, BigInt(body.length))
	return concatBytes([
		new Uint8Array(lengths.buffer, 0, 4),
		headerBytes,
		new Uint8Array(lengths.buffer, 4, 8),
		body,
	])
}

/** The parts of a sync server that one vault needs, in memory. */
export class TestServer {
	private readonly files = new Map<string, Uint8Array[]>()
	private readonly changes: object[] = []
	overview: unknown = {
		vault: { id: "vault" },
		my_role: "owner",
		my_access: { all: true, base: "edit", rules: [] },
	}

	/** A request that never arrives, such as `POST /files`. */
	broken: string | null = null

	versions(filePath: string): number {
		return this.files.get(filePath)?.length ?? 0
	}

	put(filePath: string, content: Uint8Array | string): void {
		const bytes = typeof content === "string" ? utf8Encode(content) : content
		this.files.set(filePath, [...(this.files.get(filePath) ?? []), bytes])
	}

	remove(filePath: string): void {
		this.files.delete(filePath)
	}

	/** Moves a file as another device does. */
	move(oldPath: string, newPath: string): void {
		this.files.set(newPath, this.files.get(oldPath) ?? [])
		this.remove(oldPath)
		this.changes.push({
			id: this.changes.length + 1,
			event_type: "file_renamed",
			file_path: newPath,
			old_path: oldPath,
			version: this.versions(newPath),
			actor_id: "owner",
			device_id: "other",
		})
	}

	content(filePath: string): Uint8Array | undefined {
		return this.files.get(filePath)?.at(-1)
	}

	paths(): string[] {
		return [...this.files.keys()]
	}

	private info(filePath: string) {
		const versions = this.files.get(filePath) ?? []
		const content = versions.at(-1) ?? new Uint8Array()
		return {
			file_path: filePath,
			version: versions.length,
			checksum: hashBytes(content),
			size_bytes: content.length,
		}
	}

	readonly fetch = async (input: string, init: RequestInit = {}): Promise<Response> => {
		const url = new URL(input)
		const route = `${init.method} ${url.pathname.replace(/^\/(sync|vaults)\/v1\/(vaults\/)?vault/, "")}`
		const filePath = url.searchParams.get("path") ?? ""
		if (route === this.broken) throw new TypeError("connection lost")
		switch (route) {
			case "GET /overview":
				return Response.json(this.overview)
			case "GET /changes":
				return Response.json(this.changes.slice(Number(url.searchParams.get("since") ?? 0)))
			case "GET /files/list":
				return Response.json(this.paths().map((known) => this.info(known)))
			case "GET /files/info":
				if (!this.files.has(filePath)) return new Response(null, { status: 404 })
				return Response.json(this.info(filePath))
			case "GET /files": {
				const versions = this.files.get(filePath) ?? []
				const version = Number(url.searchParams.get("version") ?? versions.length)
				const content = versions[version - 1]
				if (!content) return new Response(null, { status: 404 })
				return new Response(encrypt(content, VEK) as BodyInit, {
					headers: { "X-File-Version": String(version) },
				})
			}
			case "POST /files/batch": {
				const { items } = JSON.parse(String(init.body)) as { items: { path: string }[] }
				const frames = items.map(({ path: wanted }) => {
					const { version } = this.info(wanted)
					const body = encrypt(this.content(wanted) ?? new Uint8Array(), VEK)
					return batchFrame({ path: wanted, version, status: "ok" }, body)
				})
				return new Response(concatBytes(frames) as BodyInit)
			}
			case "POST /files": {
				const headers = new Headers(init.headers)
				const uploaded = decodeURIComponent(headers.get("X-File-Path") ?? "")
				const base = headers.get("X-Base-Version")
				if (base !== null && Number(base) !== (this.files.get(uploaded)?.length ?? 0)) {
					return Response.json({ code: "conflict" }, { status: 409 })
				}
				this.put(uploaded, (init.body as Uint8Array).slice(12, -16))
				return Response.json(this.info(uploaded))
			}
			case "POST /files/rename": {
				const { old_path, new_path } = JSON.parse(String(init.body))
				this.files.set(new_path, this.files.get(old_path) ?? [])
				this.remove(old_path)
				return Response.json(this.info(new_path))
			}
			case "DELETE /files":
				this.remove(filePath)
				return new Response(null, { status: 204 })
			default:
				return new Response(null, { status: 503 })
		}
	}
}

export interface TestVault {
	ctx: SyncContext
	server: TestServer
	write(filePath: string, content: Uint8Array | string): Promise<void>
	/** The file as it is on disk, or `null`. */
	read(filePath: string): Promise<Uint8Array | null>
	/** Records `content` as the version that this device and the server last agreed on. */
	settle(filePath: string, content: Uint8Array | string): Promise<void>
	dispose(): void
}

export function createTestVault(): TestVault {
	configureSyncRuntime(testRuntime)
	const vaultPath = mkdtempSync(path.join(tmpdir(), "pitaya-sync-"))
	const server = new TestServer()
	const db = new SyncDb(vaultPath)
	const ctx: SyncContext = {
		api: new ApiClient("https://sync.invalid", { fetch: server.fetch }),
		db,
		vaultId: "vault",
		vaultPath,
		vek: VEK,
		access: FULL_ACCESS,
	}
	const write = async (filePath: string, content: Uint8Array | string) => {
		const file = path.join(vaultPath, filePath)
		await fs.mkdir(path.dirname(file), { recursive: true })
		await fs.writeFile(file, content)
	}
	return {
		ctx,
		server,
		write,
		read: async (filePath) => {
			const file = path.join(vaultPath, filePath)
			return existsSync(file) ? new Uint8Array(await fs.readFile(file)) : null
		},
		settle: async (filePath, content) => {
			server.put(filePath, content)
			await write(filePath, content)
			const hash = hashBytes(typeof content === "string" ? utf8Encode(content) : content)
			db.upsertFileState({
				filePath,
				localHash: hash,
				remoteHash: hash,
				ancestorHash: hash,
				localMtime: null,
				localSize: null,
				syncStatus: "synced",
				serverVersion: 1,
			})
		},
		dispose: () => {
			db.close()
			rmSync(vaultPath, { recursive: true, force: true })
		},
	}
}
