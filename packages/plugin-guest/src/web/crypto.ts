import { DOMException } from "../dom/exception"
import type { CryptoOperation, GuestHost, HashName } from "../host"
import { missingApi, reportMissing } from "../missing"
import { decodeBase64, encodeBase64, toBytes } from "./binary"

type Bytes = ArrayBuffer | ArrayBufferView

type KeyUsage =
	| "decrypt"
	| "deriveBits"
	| "deriveKey"
	| "encrypt"
	| "sign"
	| "unwrapKey"
	| "verify"
	| "wrapKey"

type KeyFormat = "raw" | "jwk" | "pkcs8" | "spki"

interface Algorithm {
	name: string
	hash?: AlgorithmIdentifier
	length?: number
	iv?: Bytes
	counter?: Bytes
	additionalData?: Bytes
	tagLength?: number
	salt?: Bytes
	info?: Bytes
	iterations?: number
}

type AlgorithmIdentifier = string | Algorithm

interface JsonWebKey {
	kty?: string
	k?: string
	alg?: string
	key_ops?: string[]
	ext?: boolean
}

type Compute = (operation: CryptoOperation, ...parts: Bytes[]) => ArrayBuffer

const hashes: Record<string, HashName> = {
	"SHA-1": "sha1",
	"SHA-256": "sha256",
	"SHA-384": "sha384",
	"SHA-512": "sha512",
}

const digestBits: Record<string, number> = {
	"SHA-1": 160,
	"SHA-256": 256,
	"SHA-384": 384,
	"SHA-512": 512,
}

const usages: Record<string, KeyUsage[]> = {
	"AES-CBC": ["encrypt", "decrypt", "wrapKey", "unwrapKey"],
	"AES-CTR": ["encrypt", "decrypt", "wrapKey", "unwrapKey"],
	"AES-GCM": ["encrypt", "decrypt", "wrapKey", "unwrapKey"],
	HMAC: ["sign", "verify"],
	PBKDF2: ["deriveKey", "deriveBits"],
	HKDF: ["deriveKey", "deriveBits"],
}

const TAG_BITS = 128

function joinBytes(parts: Bytes[]): ArrayBuffer {
	const joined = new Uint8Array(parts.reduce((total, part) => total + part.byteLength, 0))
	let offset = 0
	for (const part of parts) {
		joined.set(toBytes(part), offset)
		offset += part.byteLength
	}
	return joined.buffer
}

export function createCompute(host: GuestHost): Compute {
	return (operation, ...parts) => host.compute(JSON.stringify(operation), joinBytes(parts))
}

/** Compares without telling by its time where two values differ. */
export function equalBytes(left: Bytes, right: Bytes): boolean {
	const [first, second] = [toBytes(left), toBytes(right)]
	if (first.length !== second.length) return false
	let difference = 0
	for (let index = 0; index < first.length; index++) {
		difference |= (first[index] as number) ^ (second[index] as number)
	}
	return difference === 0
}

/** Names are not case sensitive. */
function normalize(identifier: AlgorithmIdentifier): Algorithm {
	const algorithm = typeof identifier === "string" ? { name: identifier } : identifier
	return { ...algorithm, name: `${algorithm.name}`.toUpperCase() }
}

function hashOf(identifier: AlgorithmIdentifier | undefined): string {
	if (identifier === undefined) throw new TypeError("The algorithm needs a hash")
	const { name } = normalize(identifier)
	if (!(name in hashes)) throw unsupported(name)
	return name
}

function unsupported(name: string): DOMException {
	reportMissing(`crypto.subtle (${name})`)
	return new DOMException(`${name} is not supported`, "NotSupportedError")
}

function required<Value>(value: Value | undefined, name: string): Value {
	if (value === undefined) throw new TypeError(`The algorithm needs ${name}`)
	return value
}

export class CryptoKey {
	readonly type = "secret"
	readonly extractable: boolean
	readonly algorithm: { name: string; hash?: { name: string }; length?: number }
	readonly usages: KeyUsage[]
	readonly #material: Uint8Array<ArrayBuffer>

	constructor(
		material: Uint8Array<ArrayBuffer>,
		algorithm: CryptoKey["algorithm"],
		extractable: boolean,
		allowed: KeyUsage[],
	) {
		this.#material = material
		this.algorithm = algorithm
		this.extractable = extractable
		this.usages = allowed
	}

	static $material(key: CryptoKey, name: string, usage: KeyUsage | null): Uint8Array<ArrayBuffer> {
		if (key.algorithm.name !== name || (usage && !key.usages.includes(usage))) {
			throw new DOMException("The key is not for this", "InvalidAccessError")
		}
		return key.#material
	}
}

/** The secret-key half of the Web Cryptography API. Key pairs need an engine that has them. */
export class SubtleCrypto {
	readonly #host: GuestHost
	readonly #compute: Compute

	constructor(host: GuestHost) {
		this.#host = host
		this.#compute = createCompute(host)
	}

	async digest(algorithm: AlgorithmIdentifier, data: Bytes): Promise<ArrayBuffer> {
		const hash = hashes[hashOf(algorithm)] as HashName
		return this.#compute({ op: "digest", hash }, data)
	}

	async importKey(
		format: KeyFormat,
		data: Bytes | JsonWebKey,
		identifier: AlgorithmIdentifier,
		extractable: boolean,
		allowed: KeyUsage[],
	): Promise<CryptoKey> {
		const algorithm = normalize(identifier)
		if (!(algorithm.name in usages)) throw unsupported(algorithm.name)
		if (format === "raw") {
			return this.#createKey(toBytes(data as Bytes).slice(), algorithm, extractable, allowed)
		}
		if (format !== "jwk") throw unsupported(`a key in the ${format} format`)
		const { kty, k, ext } = data as JsonWebKey
		if (kty !== "oct" || typeof k !== "string" || (extractable && ext === false)) {
			throw new DOMException("The JSON Web Key does not fit", "DataError")
		}
		const base64 = k.replace(/-/g, "+").replace(/_/g, "/")
		return this.#createKey(new Uint8Array(decodeBase64(base64)), algorithm, extractable, allowed)
	}

	async exportKey(format: KeyFormat, key: CryptoKey): Promise<ArrayBuffer | JsonWebKey> {
		if (!key.extractable) {
			throw new DOMException("The key is not extractable", "InvalidAccessError")
		}
		const material = CryptoKey.$material(key, key.algorithm.name, null)
		if (format === "raw") return material.slice().buffer
		if (format !== "jwk") throw unsupported(`a key in the ${format} format`)
		const base64 = encodeBase64(material)
		const k = base64.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")
		return { kty: "oct", k, alg: jwkAlgorithm(key), key_ops: [...key.usages], ext: true }
	}

	async generateKey(
		identifier: AlgorithmIdentifier,
		extractable: boolean,
		allowed: KeyUsage[],
	): Promise<CryptoKey> {
		const algorithm = normalize(identifier)
		if (!(algorithm.name in usages) || algorithm.name === "PBKDF2" || algorithm.name === "HKDF") {
			throw unsupported(algorithm.name)
		}
		const material = this.#host.randomBytes(keyBits(algorithm) / 8)
		return this.#createKey(new Uint8Array(material), algorithm, extractable, allowed)
	}

	async sign(identifier: AlgorithmIdentifier, key: CryptoKey, data: Bytes): Promise<ArrayBuffer> {
		return this.#hmac(identifier, key, "sign", data)
	}

	async verify(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		signature: Bytes,
		data: Bytes,
	): Promise<boolean> {
		return equalBytes(signature, this.#hmac(identifier, key, "verify", data))
	}

	async encrypt(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		data: Bytes,
	): Promise<ArrayBuffer> {
		return this.#aes(identifier, key, "encrypt", data)
	}

	async decrypt(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		data: Bytes,
	): Promise<ArrayBuffer> {
		return this.#aes(identifier, key, "decrypt", data)
	}

	async wrapKey(
		format: KeyFormat,
		key: CryptoKey,
		wrappingKey: CryptoKey,
		identifier: AlgorithmIdentifier,
	): Promise<ArrayBuffer> {
		const exported = await this.exportKey(format, key)
		const data =
			exported instanceof ArrayBuffer
				? exported
				: new TextEncoder().encode(JSON.stringify(exported))
		return this.#aes(identifier, wrappingKey, "wrapKey", data)
	}

	async unwrapKey(
		format: KeyFormat,
		wrapped: Bytes,
		unwrappingKey: CryptoKey,
		identifier: AlgorithmIdentifier,
		keyAlgorithm: AlgorithmIdentifier,
		extractable: boolean,
		allowed: KeyUsage[],
	): Promise<CryptoKey> {
		const data = this.#aes(identifier, unwrappingKey, "unwrapKey", wrapped)
		const key = format === "jwk" ? JSON.parse(new TextDecoder().decode(data)) : data
		return this.importKey(format, key, keyAlgorithm, extractable, allowed)
	}

	async deriveBits(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		length: number,
	): Promise<ArrayBuffer> {
		return this.#derive(identifier, key, "deriveBits", length)
	}

	async deriveKey(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		derived: AlgorithmIdentifier,
		extractable: boolean,
		allowed: KeyUsage[],
	): Promise<CryptoKey> {
		const algorithm = normalize(derived)
		if (!(algorithm.name in usages)) throw unsupported(algorithm.name)
		const bits = this.#derive(identifier, key, "deriveKey", keyBits(algorithm))
		return this.#createKey(new Uint8Array(bits), algorithm, extractable, allowed)
	}

	#createKey(
		material: Uint8Array<ArrayBuffer>,
		algorithm: Algorithm,
		extractable: boolean,
		allowed: KeyUsage[],
	): CryptoKey {
		const { name } = algorithm
		if (allowed.some((usage) => !usages[name]?.includes(usage))) {
			throw new DOMException(`${name} keys are not for this usage`, "SyntaxError")
		}
		const bits = material.length * 8
		if (name.startsWith("AES-") && ![128, 192, 256].includes(bits)) {
			throw new DOMException(`${name} has no keys of ${bits} bits`, "DataError")
		}
		const described: CryptoKey["algorithm"] = { name }
		if (name === "HMAC") described.hash = { name: hashOf(algorithm.hash) }
		if (name === "HMAC" || name.startsWith("AES-")) described.length = bits
		return new CryptoKey(material, described, extractable, [...allowed])
	}

	#hmac(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		usage: "sign" | "verify",
		data: Bytes,
	): ArrayBuffer {
		const { name } = normalize(identifier)
		if (name !== "HMAC") throw unsupported(name)
		const material = CryptoKey.$material(key, name, usage)
		const hash = hashes[hashOf(key.algorithm.hash)] as HashName
		return this.#compute({ op: "hmac", hash, key: material.length }, material, data)
	}

	#aes(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		usage: "encrypt" | "decrypt" | "wrapKey" | "unwrapKey",
		data: Bytes,
	): ArrayBuffer {
		const algorithm = normalize(identifier)
		const { name, tagLength = TAG_BITS, additionalData = new ArrayBuffer(0) } = algorithm
		if (!name.startsWith("AES-") || !(name in usages)) throw unsupported(name)
		const material = CryptoKey.$material(key, name, usage)
		const isCounter = name === "AES-CTR"
		const vector = isCounter
			? required(algorithm.counter, "a counter")
			: required(algorithm.iv, "an initialization vector")
		if (name === "AES-GCM" && tagLength !== TAG_BITS) {
			throw unsupported(`AES-GCM with a tag of ${tagLength} bits`)
		}
		const additional = name === "AES-GCM" ? additionalData : new ArrayBuffer(0)
		try {
			return this.#compute(
				{
					op: "aes",
					cipher: isCounter
						? { ctr: { counter: required(algorithm.length, "the counter's length") } }
						: name === "AES-GCM"
							? "gcm"
							: "cbc",
					encrypt: usage === "encrypt" || usage === "wrapKey",
					key: material.length,
					vector: vector.byteLength,
					additional: additional.byteLength,
				},
				material,
				vector,
				additional,
				data,
			)
		} catch (error) {
			throw operationError(error)
		}
	}

	#derive(
		identifier: AlgorithmIdentifier,
		key: CryptoKey,
		usage: "deriveBits" | "deriveKey",
		bits: number,
	): ArrayBuffer {
		const algorithm = normalize(identifier)
		const { name } = algorithm
		if (name !== "PBKDF2" && name !== "HKDF") throw unsupported(name)
		const material = CryptoKey.$material(key, name, usage)
		if (!Number.isInteger(bits) || bits % 8 !== 0) {
			throw new DOMException("The length has to be a multiple of 8", "OperationError")
		}
		const hash = hashes[hashOf(algorithm.hash)] as HashName
		const salt = required(algorithm.salt, "a salt")
		const sizes = { hash, salt: salt.byteLength, length: bits / 8 }
		try {
			if (name === "PBKDF2") {
				const iterations = required(algorithm.iterations, "iterations")
				return this.#compute({ op: "pbkdf2", ...sizes, iterations }, salt, material)
			}
			const info = required(algorithm.info, "an info")
			return this.#compute({ op: "hkdf", ...sizes, info: info.byteLength }, salt, info, material)
		} catch (error) {
			throw operationError(error)
		}
	}
}

function operationError(error: unknown): unknown {
	if (!(error instanceof Error) || error.name !== "OperationError") return error
	return new DOMException(error.message, "OperationError")
}

/** An HMAC key is as long as its hash's block when nothing else is asked for. */
function keyBits(algorithm: Algorithm): number {
	if (algorithm.name !== "HMAC") return required(algorithm.length, "a length")
	const bits = digestBits[hashOf(algorithm.hash)] as number
	return algorithm.length ?? (bits > 256 ? 1024 : 512)
}

function jwkAlgorithm({ algorithm }: CryptoKey): string {
	const { name, hash, length } = algorithm
	if (name === "HMAC") return `HS${hash?.name === "SHA-1" ? 1 : digestBits[hash?.name ?? ""]}`
	return `A${length}${name.slice(4)}`
}

type Encoding = "hex" | "base64" | "base64url" | "latin1" | "binary" | "utf8" | "utf-8"

type BufferLike = Uint8Array<ArrayBuffer> & { toString(encoding?: string): string }

export interface BufferConstructor {
	from(data: string | ArrayBuffer | Uint8Array, encoding?: string): BufferLike
	concat(parts: Uint8Array[]): BufferLike
	alloc(size: number): BufferLike
}

const nodeHashes: Record<string, HashName> = {
	md5: "md5",
	sha1: "sha1",
	sha224: "sha224",
	sha256: "sha256",
	sha384: "sha384",
	sha512: "sha512",
}

function nodeHash(name: string): HashName {
	const hash = nodeHashes[name.toLowerCase().replace(/^rsa-|-/g, "")]
	if (!hash) throw missingApi(`require("crypto") (the hash ${name})`)
	return hash
}

interface NodeCryptoParts {
	Buffer: BufferConstructor
	compute: Compute
	bytes(data: string | Bytes, encoding?: string): Uint8Array<ArrayBuffer>
}

class Hash {
	readonly #crypto: NodeCryptoParts
	readonly #operation: CryptoOperation
	readonly #parts: Uint8Array<ArrayBuffer>[]
	#done = false

	constructor(
		crypto: NodeCryptoParts,
		operation: CryptoOperation,
		parts: Uint8Array<ArrayBuffer>[],
	) {
		this.#crypto = crypto
		this.#operation = operation
		this.#parts = parts
	}

	update(data: string | Bytes, encoding?: string): this {
		if (this.#done) throw new Error("Digest already called")
		this.#parts.push(this.#crypto.bytes(data, encoding).slice())
		return this
	}

	copy(): Hash {
		return new Hash(this.#crypto, this.#operation, [...this.#parts])
	}

	digest(encoding?: Encoding | "buffer"): BufferLike | string {
		if (this.#done) throw new Error("Digest already called")
		this.#done = true
		const result = this.#crypto.Buffer.from(this.#crypto.compute(this.#operation, ...this.#parts))
		return encoding && encoding !== "buffer" ? result.toString(encoding) : result
	}
}

/** The members of Node's `crypto` that need no key pairs and no streams. */
export function createNodeCrypto(host: GuestHost, Buffer: BufferConstructor) {
	const compute = createCompute(host)
	const bytes = (data: string | Bytes, encoding?: string): Uint8Array<ArrayBuffer> =>
		typeof data === "string" ? Buffer.from(data, encoding ?? "utf8") : toBytes(data)
	const parts: NodeCryptoParts = { Buffer, compute, bytes }

	const pbkdf2Sync = (
		password: string | Bytes,
		salt: string | Bytes,
		iterations: number,
		length: number,
		hash: string,
	): BufferLike => {
		const saltBytes = bytes(salt)
		return Buffer.from(
			compute(
				{
					op: "pbkdf2",
					hash: nodeHash(hash),
					salt: saltBytes.length,
					iterations,
					length,
				},
				saltBytes,
				bytes(password),
			),
		)
	}

	return {
		createHash: (name: string) => new Hash(parts, { op: "digest", hash: nodeHash(name) }, []),
		createHmac(name: string, key: string | Bytes) {
			const material = bytes(key)
			return new Hash(parts, { op: "hmac", hash: nodeHash(name), key: material.length }, [material])
		},
		getHashes: () => Object.keys(nodeHashes),
		pbkdf2Sync,
		pbkdf2(
			password: string | Bytes,
			salt: string | Bytes,
			iterations: number,
			length: number,
			hash: string,
			callback: (error: unknown, key?: BufferLike) => void,
		): void {
			setTimeout(() => {
				let key: BufferLike
				try {
					key = pbkdf2Sync(password, salt, iterations, length, hash)
				} catch (error) {
					callback(error)
					return
				}
				callback(null, key)
			}, 0)
		},
		randomBytes(length: number, callback?: (error: null, data: BufferLike) => void) {
			const data = Buffer.from(host.randomBytes(length))
			if (!callback) return data
			setTimeout(() => callback(null, data), 0)
			return undefined
		},
		timingSafeEqual(left: Bytes, right: Bytes): boolean {
			if (left.byteLength !== right.byteLength) {
				throw new RangeError("Input buffers must have the same byte length")
			}
			return equalBytes(left, right)
		},
	}
}
