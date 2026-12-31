/** Reads the binary format of WebAssembly 2.0, without vectors. */

export class CompileError extends Error {
	override name = "CompileError"
}

export const valueTypes = {
	127: "i32",
	126: "i64",
	125: "f32",
	124: "f64",
	112: "anyfunc",
	111: "externref",
} as const

export type ValueType = (typeof valueTypes)[keyof typeof valueTypes]
export type ExternalKind = "function" | "table" | "memory" | "global"

export interface FunctionType {
	parameters: readonly ValueType[]
	results: readonly ValueType[]
	/** The same for equal types, also across modules. */
	key: string
}

export interface TableLimits {
	element: ValueType
	initial: number
	maximum: number | null
}

export interface MemoryLimits {
	initial: number
	maximum: number | null
}

export interface GlobalType {
	value: ValueType
	isMutable: boolean
}

export type Import = { module: string; name: string } & (
	| { kind: "function"; type: FunctionType }
	| { kind: "table"; type: TableLimits }
	| { kind: "memory"; type: MemoryLimits }
	| { kind: "global"; type: GlobalType }
)

export interface Export {
	name: string
	kind: ExternalKind
	index: number
}

/** A value that is known when the module starts. */
export type Initial =
	| { type: "number"; value: number }
	| { type: "i64"; low: number; high: number }
	| { type: "null" }
	| { type: "function"; index: number }
	| { type: "global"; index: number }

export type SegmentMode = "active" | "passive" | "declared"

export interface ElementSegment {
	mode: SegmentMode
	table: number
	offset: Initial | null
	items: readonly Initial[]
}

export interface DataSegment {
	mode: SegmentMode
	offset: Initial | null
	bytes: Uint8Array
}

export interface FunctionBody {
	type: FunctionType
	start: number
	end: number
}

export interface ParsedModule {
	bytes: Uint8Array
	types: readonly FunctionType[]
	imports: readonly Import[]
	/** Those of imported functions and then of its own. */
	functionTypes: readonly FunctionType[]
	bodies: readonly FunctionBody[]
	tables: readonly TableLimits[]
	memories: readonly MemoryLimits[]
	globals: readonly { type: GlobalType; initial: Initial }[]
	/** The types of imported globals and then of its own. */
	globalTypes: readonly GlobalType[]
	exports: readonly Export[]
	start: number | null
	elements: readonly ElementSegment[]
	data: readonly DataSegment[]
	custom: readonly { name: string; bytes: Uint8Array }[]
}

const kinds: readonly ExternalKind[] = ["function", "table", "memory", "global"]
const numbers = new DataView(new ArrayBuffer(8))

export class Reader {
	readonly bytes: Uint8Array
	at: number
	readonly end: number

	constructor(bytes: Uint8Array, at = 0, end = bytes.length) {
		this.bytes = bytes
		this.at = at
		this.end = end
	}

	byte(): number {
		if (this.at >= this.end) throw new CompileError(`The module ends too early at ${this.at}`)
		return this.bytes[this.at++] as number
	}

	unsigned(): number {
		let value = 0
		for (let shift = 0; shift < 35; shift += 7) {
			const byte = this.byte()
			value += (byte & 0x7f) * 2 ** shift
			if (byte < 0x80) return value
		}
		throw new CompileError(`A number at ${this.at} is too long`)
	}

	signed(): number {
		let value = 0
		let shift = 0
		let byte: number
		do {
			byte = this.byte()
			value |= (byte & 0x7f) << shift
			shift += 7
		} while (byte >= 0x80 && shift < 35)
		return shift < 32 && byte & 0x40 ? value | (-1 << shift) : value
	}

	signed64(): { low: number; high: number } {
		let value = 0n
		let shift = 0n
		let byte: number
		do {
			byte = this.byte()
			value |= BigInt(byte & 0x7f) << shift
			shift += 7n
		} while (byte >= 0x80 && shift < 70n)
		if (byte & 0x40) value -= 1n << shift
		return {
			low: Number(BigInt.asIntN(32, value)),
			high: Number(BigInt.asIntN(32, value >> 32n)),
		}
	}

	float32(): number {
		for (let index = 0; index < 4; index++) numbers.setUint8(index, this.byte())
		return numbers.getFloat32(0, true)
	}

	float64(): number {
		for (let index = 0; index < 8; index++) numbers.setUint8(index, this.byte())
		return numbers.getFloat64(0, true)
	}

	take(length: number): Uint8Array {
		const start = this.at
		if (start + length > this.end) throw new CompileError(`The module ends too early at ${start}`)
		this.at += length
		return this.bytes.subarray(start, this.at)
	}

	text(): string {
		return new TextDecoder().decode(this.take(this.unsigned()))
	}

	list<Item>(read: () => Item): Item[] {
		const items: Item[] = []
		for (let left = this.unsigned(); left > 0; left--) items.push(read())
		return items
	}

	valueType(): ValueType {
		const code = this.byte()
		const type = valueTypes[code as keyof typeof valueTypes]
		if (!type) throw new CompileError(`Unknown type 0x${code.toString(16)} at ${this.at - 1}`)
		return type
	}

	limits(): { initial: number; maximum: number | null } {
		const flags = this.byte()
		if (flags > 1) throw new CompileError("Shared and 64-bit memories do not work in plugins")
		return { initial: this.unsigned(), maximum: flags === 1 ? this.unsigned() : null }
	}

	table(): TableLimits {
		const element = this.valueType()
		return { element, ...this.limits() }
	}

	global(): GlobalType {
		return { value: this.valueType(), isMutable: this.byte() === 1 }
	}

	kind(): ExternalKind {
		const kind = kinds[this.byte()]
		if (!kind) throw new CompileError(`Unknown kind of import or export at ${this.at - 1}`)
		return kind
	}

	initial(): Initial {
		const code = this.byte()
		const value = this.initialValue(code)
		if (this.byte() !== 0x0b) {
			throw new CompileError(`The value at ${this.at} is not a constant that is supported`)
		}
		return value
	}

	private initialValue(code: number): Initial {
		switch (code) {
			case 0x41:
				return { type: "number", value: this.signed() }
			case 0x42:
				return { type: "i64", ...this.signed64() }
			case 0x43:
				return { type: "number", value: this.float32() }
			case 0x44:
				return { type: "number", value: this.float64() }
			case 0x23:
				return { type: "global", index: this.unsigned() }
			case 0xd0:
				this.byte()
				return { type: "null" }
			case 0xd2:
				return { type: "function", index: this.unsigned() }
			default:
				throw new CompileError(`Unknown constant 0x${code.toString(16)} at ${this.at - 1}`)
		}
	}
}

function functionType(reader: Reader): FunctionType {
	if (reader.byte() !== 0x60) throw new CompileError(`Unknown type at ${reader.at - 1}`)
	const parameters = reader.list(() => reader.valueType())
	const results = reader.list(() => reader.valueType())
	return { parameters, results, key: `${parameters.join()}:${results.join()}` }
}

function at<Item>(items: readonly Item[], index: number, name: string): Item {
	const item = items[index]
	if (item === undefined) throw new CompileError(`There is no ${name} ${index}`)
	return item
}

function readImport(reader: Reader, types: readonly FunctionType[]): Import {
	const names = { module: reader.text(), name: reader.text() }
	const kind = reader.kind()
	switch (kind) {
		case "function":
			return { ...names, kind, type: at(types, reader.unsigned(), "type") }
		case "table":
			return { ...names, kind, type: reader.table() }
		case "memory":
			return { ...names, kind, type: reader.limits() }
		case "global":
			return { ...names, kind, type: reader.global() }
	}
}

function readElements(reader: Reader): ElementSegment {
	const flags = reader.unsigned()
	const isActive = (flags & 1) === 0
	const table = isActive && flags & 2 ? reader.unsigned() : 0
	const offset = isActive ? reader.initial() : null
	const hasExpressions = (flags & 4) !== 0
	if (flags & 3) hasExpressions ? reader.valueType() : reader.byte()
	const items = reader.list<Initial>(() =>
		hasExpressions ? reader.initial() : { type: "function", index: reader.unsigned() },
	)
	const mode = isActive ? "active" : flags & 2 ? "declared" : "passive"
	return { mode, table, offset, items }
}

function readData(reader: Reader): DataSegment {
	const flags = reader.unsigned()
	if (flags === 2) reader.unsigned()
	const offset = flags === 1 ? null : reader.initial()
	const bytes = reader.take(reader.unsigned())
	return { mode: offset ? "active" : "passive", offset, bytes }
}

export function parseModule(bytes: Uint8Array): ParsedModule {
	const reader = new Reader(bytes)
	const header = [0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]
	if (header.some((byte) => reader.byte() !== byte)) {
		throw new CompileError("This is not a module of WebAssembly 1")
	}
	let types: FunctionType[] = []
	let imports: Import[] = []
	let functions: FunctionType[] = []
	let tables: TableLimits[] = []
	let memories: MemoryLimits[] = []
	let globals: ParsedModule["globals"] = []
	let exports: Export[] = []
	let start: number | null = null
	let elements: ElementSegment[] = []
	let bodies: FunctionBody[] = []
	let data: DataSegment[] = []
	const custom: { name: string; bytes: Uint8Array }[] = []

	while (reader.at < bytes.length) {
		const id = reader.byte()
		const length = reader.unsigned()
		const part = new Reader(bytes, reader.at, reader.at + length)
		reader.take(length)
		switch (id) {
			case 0:
				custom.push({ name: part.text(), bytes: bytes.slice(part.at, part.end) })
				break
			case 1:
				types = part.list(() => functionType(part))
				break
			case 2:
				imports = part.list(() => readImport(part, types))
				break
			case 3:
				functions = part.list(() => at(types, part.unsigned(), "type"))
				break
			case 4:
				tables = part.list(() => part.table())
				break
			case 5:
				memories = part.list(() => part.limits())
				break
			case 6:
				globals = part.list(() => ({ type: part.global(), initial: part.initial() }))
				break
			case 7:
				exports = part.list(() => ({
					name: part.text(),
					kind: part.kind(),
					index: part.unsigned(),
				}))
				break
			case 8:
				start = part.unsigned()
				break
			case 9:
				elements = part.list(() => readElements(part))
				break
			case 10: {
				let index = 0
				bodies = part.list(() => {
					const size = part.unsigned()
					const start = part.at
					part.take(size)
					return { type: at(functions, index++, "function"), start, end: start + size }
				})
				break
			}
			case 11:
				data = part.list(() => readData(part))
				break
			case 12:
				break
			default:
				throw new CompileError(`A module with a section ${id} does not work in plugins`)
		}
	}
	if (bodies.length !== functions.length) throw new CompileError("Some functions have no code")
	const imported = imports.flatMap((it) => (it.kind === "function" ? [it.type] : []))
	const importedGlobals = imports.flatMap((it) => (it.kind === "global" ? [it.type] : []))
	return {
		bytes,
		types,
		imports,
		functionTypes: [...imported, ...functions],
		bodies,
		tables,
		memories,
		globals,
		globalTypes: [...importedGlobals, ...globals.map(({ type }) => type)],
		exports,
		start,
		elements,
		data,
		custom,
	}
}
