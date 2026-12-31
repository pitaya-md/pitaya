import { EventTarget } from "../dom/events"
import { DOMException } from "../dom/exception"
import { toBytes } from "./binary"
import { Blob, File } from "./blob"

/** A value as JSON: a primitive that JSON keeps, or one of these. */
type Encoded =
	| string
	| number
	| boolean
	| null
	| [object: number]
	| ["undefined"]
	| ["number", string]
	| ["bigint", string]

/** An object, with the objects it refers to by their place in the list. */
type ObjectRecord = [kind: string, ...parts: Encoded[]]

interface Header {
	root: Encoded
	objects: ObjectRecord[]
	/** The length of each buffer that follows the header. */
	buffers: number[]
}

const errorTypes: Record<string, new (message: string) => Error> = {
	Error,
	EvalError,
	RangeError,
	ReferenceError,
	SyntaxError,
	TypeError,
	URIError,
}

const viewTypes: Record<
	string,
	new (
		buffer: ArrayBuffer,
		offset: number,
		length: number,
	) => ArrayBufferView
> = {
	BigInt64Array,
	BigUint64Array,
	DataView,
	Float32Array,
	Float64Array,
	Int8Array,
	Int16Array,
	Int32Array,
	Uint8Array,
	Uint8ClampedArray,
	Uint16Array,
	Uint32Array,
}

const HEADER_LENGTH = 4

function uncloneable(value: unknown): DOMException {
	const name = typeof value === "object" ? (value?.constructor?.name ?? "Object") : typeof value
	return new DOMException(`A ${name} could not be cloned`, "DataCloneError")
}

function viewName(view: ArrayBufferView): string {
	for (const [name, View] of Object.entries(viewTypes)) if (view instanceof View) return name
	throw uncloneable(view)
}

class Serializer {
	readonly objects: ObjectRecord[] = []
	readonly buffers: Uint8Array[] = []
	readonly #indexes = new Map<object, number>()
	readonly #queue: object[] = []

	encode(value: unknown): Encoded {
		switch (typeof value) {
			case "string":
			case "boolean":
				return value
			case "number":
				return Number.isFinite(value) && !Object.is(value, -0)
					? value
					: ["number", Object.is(value, -0) ? "-0" : `${value}`]
			case "undefined":
				return ["undefined"]
			case "bigint":
				return ["bigint", `${value}`]
			case "object":
				return value === null ? null : [this.#index(value)]
			default:
				throw uncloneable(value)
		}
	}

	/** Objects wait in a queue, so that a deep value cannot use up the stack. */
	finish(root: Encoded): Header {
		for (let next = 0; next < this.#queue.length; next++) {
			this.objects[next] = this.#describe(this.#queue[next] as object)
		}
		return { root, objects: this.objects, buffers: this.buffers.map((bytes) => bytes.length) }
	}

	#index(object: object): number {
		const known = this.#indexes.get(object)
		if (known !== undefined) return known
		const index = this.#queue.push(object) - 1
		this.#indexes.set(object, index)
		return index
	}

	#buffer(bytes: Uint8Array): number {
		return this.buffers.push(bytes) - 1
	}

	#describe(object: object): ObjectRecord {
		if (Array.isArray(object)) return this.#describeArray(object)
		if (object instanceof Date) return ["date", this.encode(object.getTime())]
		if (object instanceof RegExp) return ["regexp", object.source, object.flags]
		if (object instanceof Map) {
			return ["map", ...[...object].flat(1).map((item) => this.encode(item))]
		}
		if (object instanceof Set) return ["set", ...[...object].map((item) => this.encode(item))]
		if (object instanceof ArrayBuffer) return ["buffer", this.#buffer(new Uint8Array(object))]
		if (ArrayBuffer.isView(object)) {
			const length = "length" in object ? (object.length as number) : object.byteLength
			return ["view", viewName(object), this.encode(object.buffer), object.byteOffset, length]
		}
		if (object instanceof File) {
			const { name, type, lastModified } = object
			return ["file", this.#buffer(object.$bytes), type, name, lastModified]
		}
		if (object instanceof Blob) return ["blob", this.#buffer(object.$bytes), object.type]
		if (object instanceof DOMException) return ["exception", object.message, object.name]
		if (object instanceof Error) {
			const name = Object.hasOwn(errorTypes, object.name) ? object.name : "Error"
			const cause = "cause" in object ? [this.encode(object.cause)] : []
			return ["error", name, `${object.message}`, this.encode(object.stack), ...cause]
		}
		if (object instanceof Boolean || object instanceof Number || object instanceof String) {
			return ["wrapper", this.encode(object.valueOf())]
		}
		if (
			object instanceof EventTarget ||
			object instanceof Promise ||
			object instanceof WeakMap ||
			object instanceof WeakSet ||
			object instanceof WeakRef
		) {
			throw uncloneable(object)
		}
		return ["object", ...this.#members(object)]
	}

	#describeArray(array: unknown[]): ObjectRecord {
		const keys = Object.keys(array)
		if (keys.length === array.length && keys.every((key, index) => key === `${index}`)) {
			return ["array", ...array.map((item) => this.encode(item))]
		}
		return ["sparse", array.length, ...this.#members(array)]
	}

	#members(object: object): Encoded[] {
		return Object.entries(object).flatMap(([key, value]) => [key, this.encode(value)])
	}
}

/**
 * The structured clone algorithm's serialization: a JSON header, and the bytes of its buffers.
 * Workers and IndexedDB carry values in this form.
 */
export function serialize(value: unknown): ArrayBuffer {
	const serializer = new Serializer()
	const header = serializer.finish(serializer.encode(value))
	const text = new TextEncoder().encode(JSON.stringify(header))
	const start = HEADER_LENGTH + text.length
	const length = serializer.buffers.reduce((total, bytes) => total + bytes.length, start)
	const result = new Uint8Array(length)
	new DataView(result.buffer).setUint32(0, text.length)
	result.set(text, HEADER_LENGTH)
	let offset = start
	for (const bytes of serializer.buffers) {
		result.set(bytes, offset)
		offset += bytes.length
	}
	return result.buffer
}

/** Assigning `__proto__` would change the prototype instead. */
function assign(target: Record<string, unknown>, key: string, value: unknown): void {
	if (key !== "__proto__") target[key] = value
	else {
		Object.defineProperty(target, key, {
			value,
			configurable: true,
			enumerable: true,
			writable: true,
		})
	}
}

export function deserialize(data: ArrayBuffer): unknown {
	const bytes = toBytes(data)
	const start = HEADER_LENGTH + new DataView(data).getUint32(0)
	const text = new TextDecoder().decode(bytes.subarray(HEADER_LENGTH, start))
	const { root, objects, buffers }: Header = JSON.parse(text)
	let offset = start
	const contents = buffers.map((length) => {
		offset += length
		return data.slice(offset - length, offset)
	})
	const results: unknown[] = []

	const decode = (value: Encoded | undefined): unknown => {
		if (!Array.isArray(value)) return value
		const [kind, detail] = value
		if (typeof kind === "number") return results[kind]
		if (kind === "undefined") return undefined
		return kind === "bigint" ? BigInt(detail as string) : Number(detail)
	}
	const create = ([kind, ...parts]: ObjectRecord): unknown => {
		const content = () => contents[parts[0] as number] as ArrayBuffer
		switch (kind) {
			case "array":
				return new Array(parts.length)
			case "sparse":
				return new Array(parts[0] as number)
			case "date":
				return new Date(decode(parts[0]) as number)
			case "regexp":
				return new RegExp(parts[0] as string, parts[1] as string)
			case "map":
				return new Map()
			case "set":
				return new Set()
			case "buffer":
				return content()
			case "blob":
				return new Blob([content()], { type: parts[1] as string })
			case "file":
				return new File([content()], parts[2] as string, {
					type: parts[1] as string,
					lastModified: parts[3] as number,
				})
			case "exception":
				return new DOMException(parts[0] as string, parts[1] as string)
			case "error": {
				const error = new (errorTypes[parts[0] as string] ?? Error)(parts[1] as string)
				const stack = decode(parts[2])
				if (typeof stack === "string") {
					Object.defineProperty(error, "stack", {
						value: stack,
						configurable: true,
						writable: true,
					})
				}
				return error
			}
			case "wrapper":
				return Object(decode(parts[0]))
			default:
				return {}
		}
	}
	/** A record's members can refer to any other record, so they come after every object exists. */
	const fill = ([kind, ...parts]: ObjectRecord, target: object): void => {
		switch (kind) {
			case "array":
				parts.forEach((item, index) => {
					;(target as unknown[])[index] = decode(item)
				})
				return
			case "map":
				for (let at = 0; at < parts.length; at += 2) {
					;(target as Map<unknown, unknown>).set(decode(parts[at]), decode(parts[at + 1]))
				}
				return
			case "set":
				for (const item of parts) (target as Set<unknown>).add(decode(item))
				return
			case "error":
				if (parts.length > 3) {
					Object.defineProperty(target, "cause", {
						value: decode(parts[3]),
						configurable: true,
						writable: true,
					})
				}
				return
			case "object":
			case "sparse":
				for (let at = kind === "sparse" ? 1 : 0; at < parts.length; at += 2) {
					assign(target as Record<string, unknown>, parts[at] as string, decode(parts[at + 1]))
				}
		}
	}

	const views: number[] = []
	objects.forEach((record, index) => {
		if (record[0] === "view") views.push(index)
		else results[index] = create(record)
	})
	for (const index of views) {
		const [, name, buffer, from, length] = objects[index] as ObjectRecord
		const View = viewTypes[name as string] as (typeof viewTypes)[string]
		results[index] = new View(decode(buffer) as ArrayBuffer, from as number, length as number)
	}
	objects.forEach((record, index) => {
		fill(record, results[index] as object)
	})
	return decode(root)
}

/** Buffers that move to another owner are empty for the sender afterwards. */
export function transfer(items: Iterable<unknown> | undefined): void {
	for (const item of items ?? []) {
		if (!(item instanceof ArrayBuffer)) throw uncloneable(item)
		const detach: unknown = Reflect.get(item, "transfer")
		if (typeof detach === "function") detach.call(item)
	}
}

export interface TransferOptions {
	transfer?: Iterable<unknown>
}

export function serializeMessage(
	value: unknown,
	options: Iterable<unknown> | TransferOptions = {},
): ArrayBuffer {
	const items = Symbol.iterator in options ? options : options.transfer
	const data = serialize(value)
	transfer(items)
	return data
}

export function structuredClone<Value>(value: Value, options?: TransferOptions): Value {
	return deserialize(serializeMessage(value, options)) as Value
}
