import { defineEventHandlers, Event, EventTarget } from "../dom/events"
import { encodeBase64, toBytes } from "./binary"

type BlobPart = string | ArrayBuffer | ArrayBufferView | Blob

export class Blob {
	readonly $bytes: Uint8Array<ArrayBuffer>
	readonly size: number
	readonly type: string

	constructor(parts: Iterable<BlobPart> = [], options: { type?: string } = {}) {
		const chunks = [...parts].map((part) => {
			if (part instanceof Blob) return part.$bytes
			if (part instanceof ArrayBuffer || ArrayBuffer.isView(part)) return toBytes(part)
			return new TextEncoder().encode(`${part}`)
		})
		this.size = chunks.reduce((total, chunk) => total + chunk.length, 0)
		this.$bytes = new Uint8Array(this.size)
		let offset = 0
		for (const chunk of chunks) {
			this.$bytes.set(chunk, offset)
			offset += chunk.length
		}
		this.type = options.type?.toLowerCase() ?? ""
	}

	async arrayBuffer(): Promise<ArrayBuffer> {
		return this.$bytes.slice().buffer
	}

	async bytes(): Promise<Uint8Array> {
		return this.$bytes.slice()
	}

	async text(): Promise<string> {
		return new TextDecoder().decode(this.$bytes)
	}

	slice(start?: number, end?: number, type = ""): Blob {
		return new Blob([this.$bytes.slice(start, end)], { type })
	}
}

export class File extends Blob {
	readonly name: string
	readonly lastModified: number

	constructor(
		parts: Iterable<BlobPart>,
		name: string,
		options: { type?: string; lastModified?: number } = {},
	) {
		super(parts, options)
		this.name = name
		this.lastModified = options.lastModified ?? Date.now()
	}
}

export class FileReader extends EventTarget {
	static readonly EMPTY = 0
	static readonly LOADING = 1
	static readonly DONE = 2
	readyState = 0
	result: string | ArrayBuffer | null = null
	readonly error = null

	readAsText(blob: Blob): void {
		this.$finish(() => new TextDecoder().decode(blob.$bytes))
	}

	readAsArrayBuffer(blob: Blob): void {
		this.$finish(() => blob.$bytes.slice().buffer)
	}

	readAsDataURL(blob: Blob): void {
		this.$finish(
			() => `data:${blob.type || "application/octet-stream"};base64,${encodeBase64(blob.$bytes)}`,
		)
	}

	abort(): void {
		this.readyState = FileReader.DONE
	}

	$finish(read: () => string | ArrayBuffer): void {
		this.readyState = FileReader.LOADING
		queueMicrotask(() => {
			if (this.readyState !== FileReader.LOADING) return
			this.result = read()
			this.readyState = FileReader.DONE
			this.dispatchEvent(new Event("load"))
			this.dispatchEvent(new Event("loadend"))
		})
	}
}
defineEventHandlers(FileReader.prototype, [
	"load",
	"loadend",
	"loadstart",
	"progress",
	"error",
	"abort",
])
