import {
	createCipheriv,
	createDecipheriv,
	createHash,
	createPrivateKey,
	createPublicKey,
	diffieHellman,
	hkdfSync,
} from "node:crypto"
import { readFileSync } from "node:fs"
import type { CryptoPrimitives, SyncPreferences } from "@pitaya/platform"
import { hashBytes } from "@pitaya/platform/hash"
import { createDefaultSyncPreferences } from "@pitaya/platform/sync-rules"
import {
	ApiClient,
	downloadBatch,
	getServerCapabilities,
	getVaultOverview,
	listChanges,
	listFileIndex,
	listPendingVaultKeys,
	mapEffectiveAccess,
	mapRemoteChange,
	requestPrelogin,
	SyncError,
} from "@pitaya/sync-api"
import { beforeAll, describe, expect, it } from "vitest"
import { accessFor, accessLevel } from "../access"
import { decodeText, fromBase64, toBase64, utf8Encode } from "../bytes"
import { attemptAutoMerge } from "../conflict"
import { decrypt } from "../crypto"
import type { FileState } from "../db"
import { keyFingerprint, openSealedVaultKey, sealVaultKey } from "../keys"
import { hasConflictMarkers, mergeJson, mergeMarkdown, takeConflictSide } from "../merge"
import { type LocalFileInfo, planFullSync, planRemoteChange } from "../planner"
import { configureSyncRuntime, type SyncRuntime } from "../runtime"
import { createRandom, type Random } from "./random"
import { batchFrame } from "./testVault"

const FIXTURES = "../../../../fixtures/sync"
const PKCS8_PREFIX = Buffer.from("302e020100300506032b656e04220420", "hex")
const SPKI_PREFIX = Buffer.from("302a300506032b656e032100", "hex")

const queued: Uint8Array[] = []

function queueRandom(...values: Uint8Array[]): void {
	queued.push(...values)
}

function randomBytes(length: number): Uint8Array {
	const value = queued.shift()
	if (value?.length !== length) throw new Error(`No queued random value of ${length} bytes`)
	return value
}

const privateKeyObject = (key: Uint8Array) =>
	createPrivateKey({ key: Buffer.concat([PKCS8_PREFIX, key]), format: "der", type: "pkcs8" })
const publicKeyObject = (key: Uint8Array) =>
	createPublicKey({ key: Buffer.concat([SPKI_PREFIX, key]), format: "der", type: "spki" })
const x25519PublicKey = (key: Uint8Array) =>
	Uint8Array.from(
		createPublicKey(privateKeyObject(key))
			.export({ format: "der", type: "spki" })
			.subarray(SPKI_PREFIX.length),
	)

const nodeCrypto: CryptoPrimitives = {
	randomBytes,
	aes256GcmEncrypt: (key, nonce, plaintext) => {
		const cipher = createCipheriv("aes-256-gcm", key, nonce)
		const ciphertext = Buffer.concat([cipher.update(plaintext), cipher.final()])
		return { ciphertext, tag: cipher.getAuthTag() }
	},
	aes256GcmDecrypt: (key, nonce, ciphertext, tag) => {
		const decipher = createDecipheriv("aes-256-gcm", key, nonce)
		decipher.setAuthTag(tag)
		return Uint8Array.from(Buffer.concat([decipher.update(ciphertext), decipher.final()]))
	},
	hkdfSha256: (ikm, salt, info, length) =>
		new Uint8Array(hkdfSync("sha256", ikm, salt, info, length)),
	x25519GenerateKeyPair: () => {
		const privateKey = randomBytes(32)
		return { privateKey, publicKey: x25519PublicKey(privateKey) }
	},
	x25519PublicKey,
	x25519SharedSecret: (privateKey, publicKey) =>
		diffieHellman({
			privateKey: privateKeyObject(privateKey),
			publicKey: publicKeyObject(publicKey),
		}),
	sha256: (data) => createHash("sha256").update(data).digest(),
	gzip: () => Promise.reject(new Error("unused")),
	gunzip: () => Promise.reject(new Error("unused")),
}

beforeAll(() => configureSyncRuntime({ crypto: nodeCrypto } as SyncRuntime))

const seedBytes = (label: string, length: number) =>
	Uint8Array.from(
		createHash("sha512").update(`pitaya fixture ${label}`).digest().subarray(0, length),
	)

function formatFixture(value: Record<string, unknown>): string {
	const members = Object.entries(value).map(([key, member]) => {
		const text = Array.isArray(member)
			? `[\n${member.map((item) => JSON.stringify(item)).join(",\n")}\n]`
			: JSON.stringify(member, null, "\t")
		return `${JSON.stringify(key)}: ${text}`
	})
	return `{\n${members.join(",\n")}\n}\n`
}

function matchFixture(name: string, value: Record<string, unknown>): Promise<void> {
	return expect(formatFixture(value)).toMatchFileSnapshot(`${FIXTURES}/typescript/${name}.json`)
}

function apiAnswering(body: string | Uint8Array, headers: Record<string, string> = {}): ApiClient {
	return new ApiClient("https://sync.invalid", {
		fetch: () => Promise.resolve(new Response(body as BodyInit, { headers })),
	})
}

function secretStore(): { get(key: string): string | null; set(key: string, value: string): void } {
	const values = new Map<string, string>()
	return {
		get: (key) => values.get(key) ?? null,
		set: (key, value) => void values.set(key, value),
	}
}

describe("keys", () => {
	it("opens what the Rust client seals", () => {
		const rust = JSON.parse(
			readFileSync(new URL(`${FIXTURES}/rust.json`, import.meta.url), "utf8"),
		) as Record<string, string>
		const field = (name: string) => {
			const value = rust[name]
			if (value === undefined) throw new Error(`rust.json has no ${name}`)
			return value
		}
		const flipped = (encoded: string, index: number) => {
			const bytes = fromBase64(encoded)
			bytes[index] = (bytes[index] ?? 0) ^ 1
			return bytes
		}
		const expectOnlyIntact = (encoded: string, open: (bytes: Uint8Array) => Uint8Array) => {
			const { length } = fromBase64(encoded)
			for (let index = 0; index < length; index += 1) {
				expect(() => open(flipped(encoded, index))).toThrow()
				expect(() => open(fromBase64(encoded).subarray(0, index))).toThrow()
			}
			return toBase64(open(fromBase64(encoded)))
		}

		expect(keyFingerprint(fromBase64(field("publicKey")))).toBe(field("fingerprint"))

		const identity = fromBase64(field("privateKey"))
		expect(
			expectOnlyIntact(field("sealedVaultKey"), (bytes) => openSealedVaultKey(bytes, identity)),
		).toBe(field("vaultKey"))
		expect(() =>
			openSealedVaultKey(fromBase64(field("sealedVaultKey")), seedBytes("stranger", 32)),
		).toThrow()

		const vek = fromBase64(field("vaultKey"))
		expect(expectOnlyIntact(field("sealedNote"), (bytes) => decrypt(bytes, vek))).toBe(
			field("note"),
		)
		expect(() => decrypt(fromBase64(field("sealedNote")), seedBytes("stranger", 32))).toThrow()
	})

	it("seals the vault key that the Rust client opens", () => {
		const { vaultKey, identity, sealedVaultKey } = JSON.parse(
			readFileSync(new URL(`${FIXTURES}/typescript/keys.json`, import.meta.url), "utf8"),
		) as {
			vaultKey: string
			identity: { publicKey: string }
			sealedVaultKey: { ephemeralPrivateKey: string; nonce: string; sealed: string }
		}
		queueRandom(fromBase64(sealedVaultKey.ephemeralPrivateKey), fromBase64(sealedVaultKey.nonce))

		const sealed = sealVaultKey(fromBase64(vaultKey), fromBase64(identity.publicKey))

		expect(toBase64(sealed)).toBe(sealedVaultKey.sealed)
	})
})

const LINES = ["", "", "a", "b", "c", "# Title", "- item", "- item", "long line of text", "ção 🔋"]

function editLines(random: Random, lines: readonly string[]): string[] {
	const edited = [...lines]
	for (let count = random.below(5); count > 0; count -= 1) {
		const at = random.below(edited.length + 1)
		const kind = random.below(5)
		if (kind === 0) edited.splice(at, 1 + random.below(3))
		else if (kind === 1) edited.splice(at, 0, random.pick(LINES), random.pick(LINES))
		else if (kind === 2) edited.splice(at, 1, `${random.pick(LINES)}${random.below(3)}`)
		else if (kind === 3) edited.splice(at, 0, ...edited.slice(at, at + 3))
		else edited.splice(random.below(edited.length + 1), 0, ...edited.splice(at, 2))
	}
	return edited
}

function joinLines(random: Random, lines: readonly string[]): string {
	return lines.join("\n") + (lines.length > 0 && random.chance(0.8) ? "\n" : "")
}

const JSON_KEYS = ["a", "b", "10", "9", "nested", "ção"]

function randomJson(random: Random, depth: number): unknown {
	const kind = random.below(depth > 0 ? 7 : 4)
	if (kind === 0) return random.pick([0, 1, -1, 1.5, 1e21, 1e-7, 0.1, 123456789012345680000])
	if (kind === 1) return random.pick(["", "text", 'quote " \\ \n\u0001\u2028', "🔋"])
	if (kind === 2) return random.pick([true, false, null])
	if (kind === 3) return random.pick([[], {}, [1, 2], ["x"]])
	const value: Record<string, unknown> = {}
	for (const key of JSON_KEYS) if (random.chance(0.5)) value[key] = randomJson(random, depth - 1)
	return value
}

function editJson(random: Random, value: unknown): unknown {
	if (typeof value !== "object" || value === null || Array.isArray(value)) {
		return random.chance(0.3) ? randomJson(random, 1) : value
	}
	const edited: Record<string, unknown> = {}
	for (const [key, member] of Object.entries(value)) {
		if (!random.chance(0.15)) edited[key] = editJson(random, member)
	}
	if (random.chance(0.3)) edited[random.pick(JSON_KEYS)] = randomJson(random, 1)
	return edited
}

describe("merge", () => {
	it("produces the merges the Rust client reproduces", async () => {
		const random = createRandom(20261224)
		const markdown = Array.from({ length: 300 }, () => {
			const base = Array.from({ length: random.below(14) }, () => random.pick(LINES))
			return [
				joinLines(random, base),
				joinLines(random, editLines(random, base)),
				joinLines(random, editLines(random, base)),
			] as [string, string, string]
		})
			.concat([
				["a\nhasOwnProperty", "b\nhasOwnProperty", "a\nhasOwnProperty\nc"],
				["a\nb\n__proto__", "x\nb\n__proto__", "a\nb\ny\n__proto__"],
				["a\nb\n", "a\nx", "a\nb\nc\n"],
			])
			.map(([ancestor, local, remote]) => {
				const { kind, content } = mergeMarkdown(ancestor, local, remote)
				return { ancestor, local, remote, kind, content }
			})
		const json = Array.from({ length: 150 }, () => {
			const base = randomJson(random, 3)
			const [ancestor, local, remote] = [base, editJson(random, base), editJson(random, base)].map(
				(value) => JSON.stringify(value),
			) as [string, string, string]
			return [ancestor, local, remote] as const
		})
			.concat([
				['{"b":0}', '{"b":0,"__proto__":1}', '{"b":1}'],
				['{"a":{"x":1,"y":1},"b":1}', '{"a":{"y":1,"x":1},"b":1}', '{"b":2}'],
			])
			.map(([ancestor, local, remote]) => {
				const { content } = mergeJson(ancestor, local, remote)
				return { ancestor, local, remote, content }
			})
		const markers = markdown
			.filter(({ kind }) => kind === "conflicts")
			.map(({ content }) => content)
			.concat(
				"",
				"=======\n",
				"<<<<<<< LOCAL",
				"<<<<<<< LOCAL\nopen\n=======\n",
				"a\n<<<<<<< LOCAL b\n",
				mergeMarkdown("Title\n", "Local\n=======\nmine\n", "Remote\n").content,
				"<<<<<<< LOCAL\na\n>>>>>>> REMOTE\n",
				"a\n>>>>>>> REMOTE\n",
				"Title\n=======\n<<<<<<< LOCAL\na\n=======\nb\n>>>>>>> REMOTE\n",
			)
			.map((text) => ({
				text,
				marked: hasConflictMarkers(text),
				local: takeConflictSide(text, "local"),
				remote: takeConflictSide(text, "remote"),
			}))
		const files = await Promise.all(
			(
				[
					["note.md", "a\n", "b\n", "c\n"],
					["NOTE.MARKDOWN", "a\nb\nc\n", "x\nb\nc\n", "a\nb\nz\n"],
					["note.md", null, "local", "remote\n"],
					["image.png", "a", "b", "c"],
					[".pitaya/app.json", '{"a":1}', '{"a":2}', '\ufeff{"a":1,"b":[]}'],
					[".pitaya/app.json", "{}", "{ broken", "{}"],
					[".pitaya/app.json", null, "{}", "{}"],
					["folder/.pitaya/app.json", "{}", '{"a":1}', '{"b":1}'],
					["data.json", "{}", '{"a":1}', '{"b":1}'],
					["note.md", "\ufeffa\nb\n", "\ufeffx\nb\n", "\ufeffa\nb\nc\n"],
					["note.md", "\ufeffa\nb\n", "a\nb\n", "\ufeffa\nb\nc\n"],
					[".pitaya/app.json", "{}", '{"a":"\\ud800"}', '{"b":1}'],
					[".pitaya/app.json", "{}", '{"a":1e999}', '{"b":1}'],
					[".pitaya/app.json", "1", "2", `${"[".repeat(127)}${"]".repeat(127)}`],
					[".pitaya/app.json", "1", "2", `${"[".repeat(128)}${"]".repeat(128)}`],
				] as const
			).map(async ([path, ancestor, local, remote]) => {
				const result = await attemptAutoMerge(path, utf8Encode(local), utf8Encode(remote), () =>
					Promise.resolve(ancestor === null ? null : utf8Encode(ancestor)),
				)
				const content = decodeText(result.content)
				return { path, ancestor, local, remote, kind: result.kind, content }
			}),
		)
		const latin1 = (text: string) => Uint8Array.from(text, (character) => character.charCodeAt(0))
		const notText = await Promise.all(
			[
				["a\nb\nc\n", "\xff\nb\nc\n", "a\nb\nz\n"],
				["a\nb\nc\n", "x\nb\nc\n", "a\nb\n\xff\n"],
				["\xff\nb\nc\n", "x\nb\nc\n", "a\nb\nz\n"],
				["\xff\nc\nd\n", "\xff\nx\nd\n", "\xff\nc\ny\n"],
			].map(async (texts) => {
				const [ancestor, local, remote] = texts.map(latin1) as [Uint8Array, Uint8Array, Uint8Array]
				const { kind, content } = await attemptAutoMerge("note.md", local, remote, () =>
					Promise.resolve(ancestor),
				)
				return {
					ancestor: toBase64(ancestor),
					local: toBase64(local),
					remote: toBase64(remote),
					kind,
					content: toBase64(content),
				}
			}),
		)
		await matchFixture("merge", { markdown, json, markers, files, notText })
	})
})

const PLAN_PATHS = ["a.md", "b.md", "team/a.md", "team/private/b.md", "img.png", ".pitaya/app.json"]
const HASHES = ["one", "two", "three"].map((text) => hashBytes(text))
const LEVELS = ["none", "view", "edit"] as const
const UNICODE_NOTES = ["ação.md", "coleção/é.md", "plain.md"]

const decompose = (text: string) => text.normalize("NFD")

interface FullSyncCase {
	remote: Array<{ file_path: string; checksum: string; version: number }>
	states: FileState[]
	local: Array<{ path: string } & LocalFileInfo>
	access: unknown
	preferences: SyncPreferences
}

async function recordFullSync({ remote, states, local, access, preferences }: FullSyncCase) {
	const { files } = await listFileIndex(apiAnswering(JSON.stringify(remote)), "vault")
	const effective = mapEffectiveAccess(access)
	const plan = planFullSync(
		files,
		new Map(states.map((state) => [state.filePath, state])),
		new Map(local.map(({ path, ...file }) => [path, file])),
		preferences,
		accessFor(effective),
	)
	const levels = PLAN_PATHS.map((path) => accessLevel(effective, path))
	return {
		remote,
		states,
		local,
		access,
		preferences,
		levels,
		plan: { ...plan, held: [...plan.held] },
	}
}

function decomposedCase(random: Random): FullSyncCase {
	const spellings = (notes: string[]) =>
		notes.flatMap((note) => [...new Set([note, decompose(note)])])
	const spell = (text: string) => (random.chance(0.5) ? decompose(text) : text)
	return {
		remote: spellings(UNICODE_NOTES)
			.filter(() => random.chance(0.6))
			.map((path) => ({ file_path: path, checksum: random.pick(HASHES), version: 2 })),
		states: spellings(UNICODE_NOTES)
			.filter(() => random.chance(0.6))
			.map((filePath) => {
				const hash = random.pick(HASHES)
				return {
					filePath,
					localHash: hash,
					remoteHash: null,
					ancestorHash: hash,
					localMtime: 1,
					localSize: 1,
					syncStatus: random.chance(0.2) ? "conflict" : "synced",
					serverVersion: 1,
				}
			}),
		local: UNICODE_NOTES.filter(() => random.chance(0.8)).map((path) => ({
			path,
			hash: random.pick(HASHES),
			mtime: 1,
			size: 1,
		})),
		access: random.chance(0.4)
			? { all: true }
			: {
					base: random.pick(LEVELS),
					rules: [
						{ path: spell("coleção/"), level: random.pick(LEVELS) },
						{ path: spell("ação.md"), level: random.pick(LEVELS) },
					],
				},
		preferences: {
			...createDefaultSyncPreferences(),
			excludedPaths: random.chance(0.2) ? [spell("coleção/")] : [],
		},
	}
}

describe("plan", () => {
	it("produces the plans the Rust client reproduces", async () => {
		const random = createRandom(7)
		const maybe = <T>(value: T, probability = 0.85) => (random.chance(probability) ? value : null)
		const fullSync: unknown[] = []
		for (let index = 0; index < 200; index += 1) {
			const paths = PLAN_PATHS.filter(() => random.chance(0.8))
			const remote = paths
				.filter(() => random.chance(0.75))
				.map((path) => ({
					file_path: path,
					checksum: random.pick(HASHES),
					version: 1 + random.below(3),
				}))
			const states = paths
				.filter(() => random.chance(0.7))
				.map((filePath) => {
					const hash = random.pick(HASHES)
					return {
						filePath,
						localHash: random.chance(0.8) ? hash : maybe(random.pick(HASHES)),
						remoteHash: null,
						ancestorHash: maybe(hash, 0.95),
						localMtime: maybe(1),
						localSize: maybe(1),
						syncStatus: random.chance(0.1) ? "conflict" : "synced",
						serverVersion: maybe(1 + random.below(3)),
					} satisfies FileState
				})
			const local = paths
				.filter(() => random.chance(0.75))
				.map((path) => ({
					path,
					hash: random.pick(HASHES),
					mtime: 1 + random.below(2),
					size: 1,
				}))
			const access = random.chance(0.4)
				? { all: true }
				: {
						base: random.pick(LEVELS),
						rules: [
							{ path: "team/", level: random.pick(LEVELS) },
							{ path: "team/private/", level: random.pick(LEVELS) },
							{ path: "a.md", level: random.pick(LEVELS) },
						].filter(() => random.chance(0.7)),
					}
			const preferences = {
				...createDefaultSyncPreferences(),
				ignoreImages: random.chance(0.3),
				syncSettings: random.chance(0.5),
				excludedPaths: random.chance(0.2) ? ["private/"] : [],
			}
			fullSync.push(await recordFullSync({ remote, states, local, access, preferences }))
		}
		const unicode = createRandom(11)
		for (let index = 0; index < 60; index += 1) {
			fullSync.push(await recordFullSync(decomposedCase(unicode)))
		}
		const change = { file_path: "a.md", version: 4, actor_id: "user", device_id: "other" }
		const created_at = "2026-01-02T03:04:05Z"
		const events = [
			{ ...change, event_type: "file_created", created_at, id: 1 },
			{ ...change, event_type: "file_updated", created_at, id: "2" },
			{ ...change, event_type: "file_updated", device_id: "own" },
			{ ...change, event_type: "file_updated", file_path: ".pitaya/local.json" },
			{ ...change, event_type: "file_deleted", id: null },
			{ ...change, event_type: "file_renamed", old_path: "old.md" },
			{ ...change, event_type: "file_renamed", metadata: { old_path: "old.md" } },
			{ ...change, event_type: "file_renamed", metadata: null },
			{ ...change, event_type: "file_archived" },
			...["file_created", "file_updated", "file_deleted", "file_renamed"].map((event_type) => ({
				...change,
				event_type,
				file_path: decompose("ação.md"),
			})),
			{ ...change, event_type: "file_renamed", old_path: decompose("ação.md") },
			{ ...change, event_type: "file_renamed", old_path: "a.md", file_path: decompose("ação.md") },
		]
		const preferences = createDefaultSyncPreferences()
		const changes = events.map((event) => {
			const { op, metadata } = planRemoteChange(mapRemoteChange(event), "own", preferences)
			return { event, op, metadata }
		})
		await matchFixture("plan", { paths: PLAN_PATHS, fullSync, changes })
	})
})

describe("wire", () => {
	it("maps the payloads the Rust client parses", async () => {
		const publicKey = toBase64(x25519PublicKey(seedBytes("member key", 32)))
		const checksum = hashBytes("content")
		const file = {
			file_path: "Notes/Título.md",
			checksum,
			version: 3,
			snapshot_id: "snapshot",
			deleted: false,
			size_bytes: 42,
			content_type: "text/markdown",
			created_at: "2026-01-02T03:04:05Z",
			updated_at: "2026-01-03T03:04:05Z",
			last_modified_by: "user-2",
			last_device_id: "device-2",
			created_by: "user-1",
		}
		const files = [file, { file_path: "a.md", version: 1, checksum: null }]
		const changes = [
			{
				id: 7,
				event_type: "file_renamed",
				file_path: "b.md",
				version: 2,
				actor_id: "user-1",
				device_id: "device-1",
				created_at: "2026-01-02T03:04:05Z",
				metadata: { old_path: "a.md" },
			},
		]
		const prelogin = {
			kdf_version: 1,
			kdf_salt: toBase64(seedBytes("kdf salt", 16)),
			kdf: { algorithm: "argon2id", memory_kib: 65536, iterations: 3, parallelism: 1 },
		}
		const accountKeys = {
			kdf_version: 1,
			kdf_salt: prelogin.kdf_salt,
			public_key: publicKey,
			encrypted_private_key: toBase64(seedBytes("wrapped", 60)),
			has_recovery: true,
		}
		const accountKeyRecord = {
			kdfVersion: accountKeys.kdf_version,
			kdfSalt: accountKeys.kdf_salt,
			publicKey: accountKeys.public_key,
			encryptedPrivateKey: accountKeys.encrypted_private_key,
			hasRecovery: accountKeys.has_recovery,
		}
		const pending = {
			pending: [
				{ user_id: "user-2", role: "editor", public_key: publicKey },
				{ user_id: "user-3", role: "guest", public_key: null },
			],
		}
		const overview = {
			vault: { id: "vault-1", name: "Team" },
			my_role: "editor",
			my_access: { all: false, base: "view", rules: [{ path: "team/", level: "edit" }] },
			members: [
				{
					user_id: "user-1",
					email: "owner@example.invalid",
					display_name: "Owner",
					role: "owner",
					has_key: true,
					public_key: publicKey,
				},
			],
		}
		const capabilities = {
			features: { collab: true },
			limits: {
				max_upload_bytes: 1000,
				batch_max_items: 100,
				batch_max_bytes: 0,
				max_concurrent_uploads_per_user: 4,
			},
		}
		const errors = [
			[401, ""],
			[403, '{"code":"insufficient_role","error":"No access"}'],
			[402, "{}"],
			[403, '{"code":"subscription_expired"}'],
			[400, '{"message":"Your plan has expired"}'],
			[409, '{"code":"conflict","error":" stale "}'],
			[410, '{"code":"cursor_expired"}'],
			[429, "slow down"],
			[503, "null"],
			[404, "[]"],
		] as const
		const batch = [
			batchFrame(
				{ path: "a.md", version: 2, status: "ok", checksum, snapshot_id: "s" },
				utf8Encode("body"),
			),
			batchFrame({ path: "b.md", version: 0, status: "not_found" }, new Uint8Array()),
			batchFrame({ path: "c.md", version: 1, status: "ok", size_bytes: 9 }, utf8Encode("ção 🔋")),
		]
		const stream = Uint8Array.from(batch.flatMap((frame) => Array.from(frame)))
		const frames: unknown[] = []
		await downloadBatch(apiAnswering(stream), "vault", [], (frame) => {
			frames.push({ ...frame, body: toBase64(frame.body) })
		})
		const answer = (payload: unknown) => apiAnswering(JSON.stringify(payload))
		const { vault, myRole, myAccess, members } = await getVaultOverview(answer(overview), "vault-1")

		await matchFixture("wire", {
			files: { payload: files, parsed: (await listFileIndex(answer(files), "vault")).files },
			changes: { payload: changes, parsed: await listChanges(answer(changes), "vault", null, 10) },
			prelogin: { payload: prelogin, parsed: await requestPrelogin(answer(prelogin), "email") },
			accountKeys: { payload: accountKeys, parsed: accountKeyRecord },
			pending: { payload: pending, parsed: await listPendingVaultKeys(answer(pending), "vault") },
			overview: { payload: overview, parsed: { vaultId: vault.id, myRole, myAccess, members } },
			capabilities: {
				payload: capabilities,
				parsed: await getServerCapabilities(answer(capabilities)),
			},
			errors: errors.map(([status, body]) => {
				const { kind, code, detail } = SyncError.fromStatus(status, "", body)
				return { status, body, kind, code, detail }
			}),
			batch: { stream: toBase64(stream), frames },
		})
	})
})
