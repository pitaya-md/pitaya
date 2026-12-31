import type { ReadableStream, ReadableStreamDefaultController } from "web-streams-polyfill"
import type { HostClient } from "../client"
import { missingApi } from "../missing"
import type { AbortSignal } from "./abort"
import { decodeBase64, toArrayBuffer } from "./binary"
import { Blob, File } from "./blob"
import { objectForUrl, URL, URLSearchParams } from "./url"

type HeadersInit = Headers | Record<string, string> | Iterable<[string, string]>

export class Headers {
	readonly $values = new Map<string, string>()

	constructor(init?: HeadersInit) {
		if (!init) return
		const entries =
			Symbol.iterator in init ? (init as Iterable<[string, string]>) : Object.entries(init)
		for (const [name, value] of entries) this.append(name, value)
	}

	append(name: string, value: string): void {
		const current = this.get(name)
		this.set(name, current === null ? value : `${current}, ${value}`)
	}

	delete(name: string): void {
		this.$values.delete(name.toLowerCase())
	}

	get(name: string): string | null {
		return this.$values.get(name.toLowerCase()) ?? null
	}

	has(name: string): boolean {
		return this.$values.has(name.toLowerCase())
	}

	set(name: string, value: string): void {
		this.$values.set(name.toLowerCase(), `${value}`.trim())
	}

	forEach(callback: (value: string, name: string, headers: Headers) => void): void {
		for (const [name, value] of this.$values) callback(value, name, this)
	}

	entries(): IterableIterator<[string, string]> {
		return this.$values.entries()
	}

	keys(): IterableIterator<string> {
		return this.$values.keys()
	}

	values(): IterableIterator<string> {
		return this.$values.values()
	}

	[Symbol.iterator](): IterableIterator<[string, string]> {
		return this.$values.entries()
	}
}

type FormValue = string | File

export class FormData {
	readonly $entries: [string, FormValue][] = []

	append(name: string, value: string | Blob, filename?: string): void {
		this.$entries.push([name, this.$value(value, filename)])
	}

	set(name: string, value: string | Blob, filename?: string): void {
		this.delete(name)
		this.append(name, value, filename)
	}

	delete(name: string): void {
		for (let index = this.$entries.length - 1; index >= 0; index--) {
			if (this.$entries[index]?.[0] === name) this.$entries.splice(index, 1)
		}
	}

	get(name: string): FormValue | null {
		return this.$entries.find(([key]) => key === name)?.[1] ?? null
	}

	getAll(name: string): FormValue[] {
		return this.$entries.filter(([key]) => key === name).map(([, value]) => value)
	}

	has(name: string): boolean {
		return this.$entries.some(([key]) => key === name)
	}

	entries(): IterableIterator<[string, FormValue]> {
		return this.$entries.values()
	}

	[Symbol.iterator](): IterableIterator<[string, FormValue]> {
		return this.$entries.values()
	}

	$value(value: string | Blob, filename = "blob"): FormValue {
		if (!(value instanceof Blob)) return `${value}`
		return value instanceof File ? value : new File([value], filename, { type: value.type })
	}

	$encode(boundary: string): Blob {
		const parts: (string | Blob)[] = []
		for (const [name, value] of this.$entries) {
			parts.push(`--${boundary}\r\nContent-Disposition: form-data; name="${name}"`)
			if (value instanceof File) {
				parts.push(
					`; filename="${value.name}"\r\nContent-Type: ${value.type || "application/octet-stream"}`,
				)
			}
			parts.push("\r\n\r\n", value, "\r\n")
		}
		parts.push(`--${boundary}--\r\n`)
		return new Blob(parts)
	}
}

export type BodyInit = string | ArrayBuffer | ArrayBufferView | Blob | URLSearchParams | FormData

interface EncodedBody {
	bytes: ArrayBuffer
	type: string | null
}

function encodeBody(body: BodyInit): EncodedBody {
	if (Object.prototype.toString.call(body) === "[object ReadableStream]") {
		throw missingApi("A stream as the body of a request or a response")
	}
	if (body instanceof Blob) return { bytes: body.$bytes.slice().buffer, type: body.type || null }
	if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) {
		return { bytes: toArrayBuffer(body), type: null }
	}
	if (body instanceof FormData) {
		const boundary = `pitaya${Math.random().toString(16).slice(2)}`
		return {
			bytes: body.$encode(boundary).$bytes.buffer,
			type: `multipart/form-data; boundary=${boundary}`,
		}
	}
	return {
		bytes: new TextEncoder().encode(`${body}`).buffer,
		type:
			body instanceof URLSearchParams
				? "application/x-www-form-urlencoded;charset=UTF-8"
				: "text/plain;charset=UTF-8",
	}
}

abstract class Body {
	bodyUsed = false
	abstract readonly $bytes: ArrayBuffer | null
	#stream: ReadableStream<Uint8Array> | null = null

	/** The host answers with everything at once, so the stream has a single piece. */
	get body(): ReadableStream<Uint8Array> | null {
		if (!this.$bytes) return null
		const streams = require("web-streams-polyfill") as typeof import("web-streams-polyfill")
		const source = {
			pull: async (controller: ReadableStreamDefaultController<Uint8Array>) => {
				controller.enqueue(new Uint8Array(await this.arrayBuffer()))
				controller.close()
			},
		}
		this.#stream ??= new streams.ReadableStream(source, { highWaterMark: 0 })
		return this.#stream
	}

	async arrayBuffer(): Promise<ArrayBuffer> {
		if (this.bodyUsed) throw new TypeError("The body was already read")
		this.bodyUsed = this.$bytes !== null
		return this.$bytes ?? new ArrayBuffer(0)
	}

	async blob(): Promise<Blob> {
		return new Blob([await this.arrayBuffer()])
	}

	async text(): Promise<string> {
		return new TextDecoder().decode(await this.arrayBuffer())
	}

	async json(): Promise<unknown> {
		return JSON.parse(await this.text())
	}
}

interface RequestInit {
	method?: string
	headers?: HeadersInit
	body?: BodyInit | null
	signal?: AbortSignal | null
}

export class Request extends Body {
	readonly url: string
	readonly method: string
	readonly headers: Headers
	readonly signal: AbortSignal | null
	readonly $bytes: ArrayBuffer | null

	constructor(input: string | URL | Request, init: RequestInit = {}) {
		super()
		const source = input instanceof Request ? input : null
		this.url = source ? source.url : `${input}`
		this.method = (init.method ?? source?.method ?? "GET").toUpperCase()
		this.headers = new Headers(init.headers ?? source?.headers)
		this.signal = init.signal ?? source?.signal ?? null
		const encoded = init.body === null || init.body === undefined ? null : encodeBody(init.body)
		this.$bytes = encoded?.bytes ?? source?.$bytes ?? null
		if (encoded?.type && !this.headers.has("content-type")) {
			this.headers.set("content-type", encoded.type)
		}
	}
}

interface ResponseInit {
	status?: number
	statusText?: string
	headers?: HeadersInit
	url?: string
}

export class Response extends Body {
	readonly status: number
	readonly statusText: string
	readonly headers: Headers
	readonly url: string
	readonly redirected = false
	readonly type = "basic"
	readonly $bytes: ArrayBuffer | null

	constructor(body: BodyInit | null = null, init: ResponseInit = {}) {
		super()
		this.status = init.status ?? 200
		this.statusText = init.statusText ?? ""
		this.headers = new Headers(init.headers)
		this.url = init.url ?? ""
		const encoded = body === null ? null : encodeBody(body)
		this.$bytes = encoded?.bytes ?? null
		if (encoded?.type && !this.headers.has("content-type")) {
			this.headers.set("content-type", encoded.type)
		}
	}

	static json(value: unknown, init: ResponseInit = {}): Response {
		return new Response(JSON.stringify(value), {
			...init,
			headers: { "content-type": "application/json", ...(init.headers as object) },
		})
	}

	get ok(): boolean {
		return this.status >= 200 && this.status < 300
	}

	clone(): Response {
		return new Response(this.$bytes, {
			status: this.status,
			statusText: this.statusText,
			headers: this.headers,
			url: this.url,
		})
	}
}

export interface HttpReply {
	status: number
	headers: Record<string, string>
}

const RESOURCES = "app://pitaya.local/vault/"

/** Whether a URL names something that the plugin or its vault holds. */
export function isLocalUrl(url: string): boolean {
	return /^(blob|data):/i.test(url) || url.startsWith(RESOURCES)
}

function decodeDataUrl(url: string): Blob {
	const comma = url.indexOf(",")
	if (comma === -1) throw new TypeError("The data URL has no data")
	const [type = "", ...parameters] = url.slice("data:".length, comma).split(";")
	const text = decodeURIComponent(url.slice(comma + 1))
	const isBase64 = parameters.at(-1)?.trim().toLowerCase() === "base64"
	const charset = parameters.filter((parameter) => parameter.includes("="))
	return new Blob([isBase64 ? decodeBase64(text) : text], {
		type: [type || "text/plain", ...charset].join(";"),
	})
}

export function createFetch(client: HostClient) {
	return async function fetch(
		input: string | URL | Request,
		init: RequestInit = {},
	): Promise<Response> {
		const request = new Request(input, init)
		request.signal?.throwIfAborted()
		const object = objectForUrl(request.url)
		if (object) return new Response(object, { url: request.url })
		if (/^data:/i.test(request.url)) return new Response(decodeDataUrl(request.url))
		if (request.url.startsWith(RESOURCES)) {
			const [address = ""] = request.url.slice(RESOURCES.length).split(/[?#]/)
			const path = decodeURI(address)
			const { body } = await client.request({ type: "vault.read-binary", path })
			return new Response(body ?? null, { url: request.url })
		}
		const aborted = new Promise<never>((_, reject) => {
			request.signal?.addEventListener("abort", () => reject(request.signal?.reason))
		})
		const sent = client.request<HttpReply>(
			{
				type: "http",
				url: new URL(request.url).href,
				method: request.method,
				headers: Object.fromEntries(request.headers),
			},
			request.$bytes ?? undefined,
		)
		const { value, body } = await Promise.race([sent, aborted])
		return new Response(body ?? null, { ...value, url: request.url })
	}
}
