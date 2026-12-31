import {
	CompileError,
	type ExternalKind,
	type FunctionType,
	type Initial,
	type ParsedModule,
	parseModule,
	type ValueType,
} from "./binary"
import { compileFunction, typeId } from "./compile"
import { numbers, RuntimeError } from "./numbers"

/**
 * WebAssembly for an engine that has none. Each function of a module becomes JavaScript when it is
 * first called. It is slower than in a browser, but a module sees the same memory as the plugin.
 */

class LinkError extends Error {
	override name = "LinkError"
}

type Run = (...values: unknown[]) => unknown

/** A function as a module sees it: an i64 is two numbers. */
interface Reference {
	type: FunctionType
	id: number
	run: Run
	/** The same function for the plugin. */
	exported?: Run
}

/** Where a global keeps its value. `low` is all of it, unless it is an i64. */
interface Cell {
	low: unknown
	high: number
}

const pageSize = 65536
const mostPages = 16384
const mostItems = 10_000_000
const references = new WeakMap<object, Reference>()

function toModule(value: unknown, type: ValueType): unknown {
	switch (type) {
		case "i32":
			return (value as number) | 0
		case "f32":
			return Math.fround(value as number)
		case "f64":
			return Number(value)
		case "i64":
			return numbers.split(BigInt(value as bigint))
		case "externref":
			return value
		case "anyfunc":
			if (value === null || value === undefined) return null
			return (
				references.get(value as object) ??
				numbers.trap("A table of functions takes only functions of a module")
			)
	}
}

function fromModule(low: unknown, high: number, type: ValueType): unknown {
	if (type === "i64") return numbers.join(low as number, high)
	return type === "anyfunc" && low ? exported(low as Reference) : low
}

/** Gives values as a function of a module takes them. */
function flattened(values: readonly unknown[], types: readonly ValueType[]): unknown[] {
	return types.flatMap((type, index) => {
		const low = toModule(values[index], type)
		return type === "i64" ? [low, numbers.high] : [low]
	})
}

function outer(values: readonly unknown[], types: readonly ValueType[]): unknown[] {
	let at = 0
	return types.map((type) => {
		const low = values[at++]
		return fromModule(low, type === "i64" ? (values[at++] as number) : 0, type)
	})
}

function exported(reference: Reference): Run {
	if (reference.exported) return reference.exported
	const { parameters, results } = reference.type
	const [first] = results
	const run: Run = (...values) => {
		const inner = parameters.length === 0 ? [] : flattened(values, parameters)
		let result: unknown
		try {
			result = reference.run(...inner)
		} catch (error) {
			// A `DataView` says it this way when an address is outside of the memory.
			if (error instanceof RangeError) throw new RuntimeError(error.message)
			throw error
		}
		if (first === undefined) return undefined
		if (results.length > 1) return outer(result as unknown[], results)
		return fromModule(result, numbers.high, first)
	}
	reference.exported = run
	references.set(run, reference)
	return run
}

function imported(value: Run, type: FunctionType): Reference {
	const known = references.get(value)
	if (known) {
		if (known.type.key !== type.key) throw new LinkError("A function has another type")
		return known
	}
	const { parameters, results } = type
	const [first] = results
	const isPlain = parameters.every((type) => type !== "i64" && type !== "anyfunc")
	const run: Run = (...values) => {
		const result = value(...(isPlain ? values : outer(values, parameters)))
		if (first === undefined) return undefined
		if (results.length > 1) return flattened([...(result as Iterable<unknown>)], results)
		return toModule(result, first)
	}
	return { type, id: typeId(type), run }
}

function checkedRange(at: number, count: number, length: number): void {
	if (at + count > length) numbers.trap("out of bounds memory or table access")
}

class Memory {
	readonly #maximum: number
	#buffer: ArrayBuffer
	view: DataView
	bytes: Uint8Array

	constructor({ initial, maximum }: { initial: number; maximum?: number | null }) {
		this.#maximum = Math.min(maximum ?? mostPages, mostPages)
		if (initial > this.#maximum) throw new RangeError("The memory is too large")
		this.#buffer = new ArrayBuffer(initial * pageSize)
		this.view = new DataView(this.#buffer)
		this.bytes = new Uint8Array(this.#buffer)
	}

	get buffer(): ArrayBuffer {
		return this.#buffer
	}

	get pages(): number {
		return this.#buffer.byteLength / pageSize
	}

	grow(count: number): number {
		const before = this.widen(count)
		if (before < 0) throw new RangeError("The memory cannot grow that much")
		return before
	}

	/** Gives the number of pages before, or -1. */
	widen(count: number): number {
		const before = this.pages
		if (before + count > this.#maximum) return -1
		const old = this.bytes
		try {
			this.#buffer = new ArrayBuffer((before + count) * pageSize)
		} catch {
			// The engine refuses what goes over the plugin's memory limit.
			return -1
		}
		this.view = new DataView(this.#buffer)
		this.bytes = new Uint8Array(this.#buffer)
		this.bytes.set(old)
		return before
	}

	copy(target: number, source: number, count: number): void {
		const [to, from, length] = [target >>> 0, source >>> 0, count >>> 0]
		checkedRange(to, length, this.bytes.length)
		checkedRange(from, length, this.bytes.length)
		this.bytes.copyWithin(to, from, from + length)
	}

	fill(target: number, value: number, count: number): void {
		const [to, length] = [target >>> 0, count >>> 0]
		checkedRange(to, length, this.bytes.length)
		this.bytes.fill(value, to, to + length)
	}

	write(target: number, bytes: Uint8Array): void {
		checkedRange(target, bytes.length, this.bytes.length)
		this.bytes.set(bytes, target)
	}
}

class Table {
	readonly #element: ValueType
	readonly #maximum: number
	readonly items: unknown[]

	constructor(
		limits: { element: ValueType; initial: number; maximum?: number | null },
		value?: unknown,
	) {
		this.#element = limits.element
		this.#maximum = Math.min(limits.maximum ?? mostItems, mostItems)
		if (limits.initial > this.#maximum) throw new RangeError("The table is too large")
		this.items = Array(limits.initial).fill(this.#inner(value))
	}

	#inner(value: unknown): unknown {
		if (value === undefined) return this.#element === "anyfunc" ? null : undefined
		return toModule(value, this.#element)
	}

	get length(): number {
		return this.items.length
	}

	get(index: number): unknown {
		if (index >>> 0 >= this.items.length) throw new RangeError("There is no such item in the table")
		return fromModule(this.items[index], 0, this.#element)
	}

	set(index: number, value?: unknown): void {
		if (index >>> 0 >= this.items.length) throw new RangeError("There is no such item in the table")
		this.items[index] = this.#inner(value)
	}

	grow(count: number, value?: unknown): number {
		const before = this.widen(count, this.#inner(value))
		if (before < 0) throw new RangeError("The table cannot grow that much")
		return before
	}

	widen(count: number, value: unknown): number {
		const before = this.items.length
		if (before + count > this.#maximum) return -1
		for (let left = count; left > 0; left--) this.items.push(value)
		return before
	}

	item(index: number): unknown {
		checkedRange(index >>> 0, 1, this.items.length)
		return this.items[index]
	}

	put(index: number, value: unknown): void {
		checkedRange(index >>> 0, 1, this.items.length)
		this.items[index] = value
	}

	fill(target: number, value: unknown, count: number): void {
		const [to, length] = [target >>> 0, count >>> 0]
		checkedRange(to, length, this.items.length)
		this.items.fill(value, to, to + length)
	}

	write(target: number, items: readonly unknown[]): void {
		checkedRange(target, items.length, this.items.length)
		for (const [index, item] of items.entries()) this.items[target + index] = item
	}
}

const cells = new WeakMap<Global, { cell: Cell; type: ValueType }>()

class Global {
	readonly #type: ValueType
	readonly #isMutable: boolean
	readonly #cell: Cell

	constructor(descriptor: { value: ValueType; mutable?: boolean }, value?: unknown, cell?: Cell) {
		this.#type = descriptor.value
		this.#isMutable = descriptor.mutable ?? false
		if (cell) this.#cell = cell
		else {
			const initial = value ?? (this.#type === "i64" ? 0n : this.#type === "externref" ? value : 0)
			const low = toModule(initial, this.#type)
			this.#cell = { low, high: this.#type === "i64" ? numbers.high : 0 }
		}
		cells.set(this, { cell: this.#cell, type: this.#type })
	}

	get value(): unknown {
		return fromModule(this.#cell.low, this.#cell.high, this.#type)
	}

	set value(value: unknown) {
		if (!this.#isMutable) throw new TypeError("This global does not change")
		this.#cell.low = toModule(value, this.#type)
		if (this.#type === "i64") this.#cell.high = numbers.high
	}

	valueOf(): unknown {
		return this.value
	}
}

function bytesOf(source: unknown): Uint8Array {
	if (ArrayBuffer.isView(source)) {
		return new Uint8Array(source.buffer, source.byteOffset, source.byteLength).slice()
	}
	if (source instanceof ArrayBuffer) return new Uint8Array(source).slice()
	throw new TypeError("A module is read from an ArrayBuffer or a typed array")
}

const parsedModules = new WeakMap<Module, ParsedModule>()

function parsed(module: Module): ParsedModule {
	const known = parsedModules.get(module)
	if (!known) throw new TypeError("This is not a WebAssembly.Module")
	return known
}

class Module {
	constructor(source: unknown) {
		parsedModules.set(this, parseModule(bytesOf(source)))
	}

	static exports(module: Module): { name: string; kind: ExternalKind }[] {
		return parsed(module).exports.map(({ name, kind }) => ({ name, kind }))
	}

	static imports(module: Module): { module: string; name: string; kind: ExternalKind }[] {
		return parsed(module).imports.map(({ module, name, kind }) => ({ module, name, kind }))
	}

	static customSections(module: Module, name: string): ArrayBuffer[] {
		const found = parsed(module).custom.filter((section) => section.name === name)
		return found.map(({ bytes }) => bytes.slice().buffer as ArrayBuffer)
	}
}

/** What the code of a module reaches as `m`. */
class Scope {
	readonly #module: ParsedModule
	readonly #references: Reference[] = []
	readonly functions: Run[] = []
	readonly memories: Memory[] = []
	readonly tables: Table[] = []
	readonly globals: Cell[] = []
	readonly #data: Uint8Array[]
	readonly #elements: (readonly unknown[])[] = []

	constructor(module: ParsedModule, imports: Record<string, Record<string, unknown>>) {
		this.#module = module
		this.#data = module.data.map(({ bytes }) => bytes)
		for (const item of module.imports) {
			const name = `${item.module}.${item.name}`
			const value = imports[item.module]?.[item.name]
			switch (item.kind) {
				case "function":
					if (typeof value !== "function") throw new LinkError(`${name} is not a function`)
					this.#addFunction(imported(value as Run, item.type))
					break
				case "memory":
					if (!(value instanceof Memory)) throw new LinkError(`${name} is not a memory`)
					this.memories.push(value)
					break
				case "table":
					if (!(value instanceof Table)) throw new LinkError(`${name} is not a table`)
					this.tables.push(value)
					break
				case "global":
					this.globals.push(this.#importedGlobal(value, item.type.value, name))
			}
		}
		for (const body of module.bodies) {
			const index = this.functions.length
			const run: Run = (...values) => {
				const source = compileFunction(module, body)
				const create = new Function(...codeNames, source) as (...values: unknown[]) => Run
				const compiled = create(this, this.memories[0], ...codeValues)
				this.functions[index] = compiled
				this.reference(index).run = compiled
				return compiled(...values)
			}
			this.#addFunction({ type: body.type, id: typeId(body.type), run })
		}
		for (const limits of module.memories) this.memories.push(new Memory(limits))
		for (const limits of module.tables) this.tables.push(new Table(limits, null))
		for (const { initial } of module.globals) this.globals.push(this.#initial(initial))
	}

	#importedGlobal(value: unknown, type: ValueType, name: string): Cell {
		const known = value instanceof Global ? cells.get(value) : undefined
		if (known) {
			if (known.type !== type) throw new LinkError(`${name} has another type`)
			return known.cell
		}
		if (typeof value !== (type === "i64" ? "bigint" : "number") && type !== "externref") {
			throw new LinkError(`${name} is not a global`)
		}
		const low = toModule(value, type)
		return { low, high: type === "i64" ? numbers.high : 0 }
	}

	#addFunction(reference: Reference): void {
		this.#references.push(reference)
		this.functions.push(reference.run)
	}

	#initial(initial: Initial): Cell {
		switch (initial.type) {
			case "number":
				return { low: initial.value, high: 0 }
			case "i64":
				return { low: initial.low, high: initial.high }
			case "null":
				return { low: null, high: 0 }
			case "function":
				return { low: this.reference(initial.index), high: 0 }
			case "global":
				return { ...(this.globals[initial.index] as Cell) }
		}
	}

	/** Fills the tables and memories, and runs what the module starts with. */
	start(): void {
		const { data, elements, start } = this.#module
		for (const { mode, table, offset, items } of elements) {
			const values = items.map((item) => this.#initial(item).low)
			this.#elements.push(mode === "passive" ? values : [])
			if (mode !== "active" || !offset) continue
			this.tables[table]?.write((this.#initial(offset).low as number) >>> 0, values)
		}
		for (const [index, { offset, bytes }] of data.entries()) {
			if (!offset) continue
			this.memories[0]?.write((this.#initial(offset).low as number) >>> 0, bytes)
			this.dropData(index)
		}
		if (start !== null) this.functions[start]?.()
	}

	exports(): Record<string, unknown> {
		const found: Record<string, unknown> = Object.create(null)
		for (const { name, kind, index } of this.#module.exports) {
			if (kind === "function") found[name] = exported(this.reference(index))
			else if (kind === "memory") found[name] = this.memories[index]
			else if (kind === "table") found[name] = this.tables[index]
			else {
				const type = this.#module.globalTypes[index]
				const descriptor = { value: type?.value ?? "i32", mutable: type?.isMutable }
				found[name] = new Global(descriptor, undefined, this.globals[index])
			}
		}
		return Object.freeze(found)
	}

	reference(index: number): Reference {
		return this.#references[index] as Reference
	}

	/** The function at a place of a table, when it has the type that the caller expects. */
	target(table: number, index: number, id: number): Reference {
		const found = this.tables[table]?.items[index >>> 0] as Reference | null | undefined
		if (!found) return numbers.trap("uninitialized element of a table")
		if (found.id !== id) numbers.trap("indirect call to a function of another type")
		return found
	}

	fillFromData(segment: number, target: number, source: number, count: number): void {
		const bytes = this.#data[segment] as Uint8Array
		checkedRange(source >>> 0, count >>> 0, bytes.length)
		const from = source >>> 0
		this.memories[0]?.write(target >>> 0, bytes.subarray(from, from + (count >>> 0)))
	}

	dropData(segment: number): void {
		this.#data[segment] = new Uint8Array()
	}

	fillFromElements(
		table: number,
		segment: number,
		target: number,
		source: number,
		count: number,
	): void {
		const items = this.#elements[segment] as readonly unknown[]
		checkedRange(source >>> 0, count >>> 0, items.length)
		const from = source >>> 0
		this.tables[table]?.write(target >>> 0, items.slice(from, from + (count >>> 0)))
	}

	dropElements(segment: number): void {
		this.#elements[segment] = []
	}

	copyTable(to: number, from: number, target: number, source: number, count: number): void {
		const items = (this.tables[from] as Table).items
		checkedRange(source >>> 0, count >>> 0, items.length)
		const start = source >>> 0
		this.tables[to]?.write(target >>> 0, items.slice(start, start + (count >>> 0)))
	}
}

const { abs, ceil, clz32, floor, fround, imul, max, min, sqrt, trunc } = Math
const code = { n: numbers, abs, ceil, clz32, floor, fround, imul, max, min, sqrt, trunc }
const codeNames = ["m", "v", ...Object.keys(code)]
const codeValues = Object.values(code)

class Instance {
	readonly exports: Record<string, unknown>

	constructor(module: Module, imports: Record<string, Record<string, unknown>> = {}) {
		const scope = new Scope(parsed(module), imports)
		this.exports = scope.exports()
		scope.start()
	}
}

type Imports = Record<string, Record<string, unknown>>

async function instantiate(source: unknown, imports?: Imports) {
	if (source instanceof Module) return new Instance(source, imports)
	const module = new Module(source)
	return { module, instance: new Instance(module, imports) }
}

type Streamed = { arrayBuffer(): Promise<ArrayBuffer> }

export const WebAssembly = {
	CompileError,
	Global,
	Instance,
	LinkError,
	Memory,
	Module,
	RuntimeError,
	Table,
	compile: async (source: unknown) => new Module(source),
	compileStreaming: async (response: Streamed | Promise<Streamed>) =>
		new Module(await (await response).arrayBuffer()),
	instantiate,
	instantiateStreaming: async (response: Streamed | Promise<Streamed>, imports?: Imports) =>
		instantiate(await (await response).arrayBuffer(), imports),
	validate(source: unknown): boolean {
		const bytes = bytesOf(source)
		try {
			// Libraries ask this way which instructions the engine has.
			const module = parseModule(bytes)
			for (const body of module.bodies) compileFunction(module, body)
			return true
		} catch {
			return false
		}
	},
}
