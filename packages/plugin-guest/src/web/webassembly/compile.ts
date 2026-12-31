import {
	CompileError,
	type FunctionBody,
	type FunctionType,
	type ParsedModule,
	Reader,
	type ValueType,
	valueTypes,
} from "./binary"

/**
 * A value on the stack whose code has not been written yet. The code has no side effects, so it can
 * run later or never, as long as nothing in `reads` changes before.
 */
interface Operand {
	type: ValueType
	low: string
	/** The high half of an i64. */
	high: string
	/** The same value as a condition, for the result of a comparison. */
	condition?: string
	constant?: number
	/** Whether it is only a name or a number, so that using it twice costs nothing. */
	isSimple: boolean
	reads: ReadonlySet<string>
}

interface Label {
	id: number
	kind: "function" | "block" | "loop" | "if"
	/** How many operands are below it. */
	height: number
	parameters: readonly ValueType[]
	results: readonly ValueType[]
}

const nothing: ReadonlySet<string> = new Set()

/** `x` and `y` stand for the operands. */
const comparisons: Record<number, string> = {
	70: "x===y",
	71: "x!==y",
	72: "x<y",
	73: "x>>>0<y>>>0",
	74: "x>y",
	75: "x>>>0>y>>>0",
	76: "x<=y",
	77: "x>>>0<=y>>>0",
	78: "x>=y",
	79: "x>>>0>=y>>>0",
}
const floatComparisons = ["x===y", "x!==y", "x<y", "x>y", "x<=y", "x>=y"]

const operations: Record<number, string> = {
	106: "(x+y|0)",
	107: "(x-y|0)",
	108: "imul(x,y)",
	113: "(x&y)",
	114: "(x|y)",
	115: "(x^y)",
	116: "(x<<y)",
	117: "(x>>y)",
	118: "(x>>>y|0)",
}
const trappingOperations: Record<number, string> = {
	109: "n.divide(x,y)",
	110: "n.divideUnsigned(x,y)",
	111: "n.rest(x,y)",
	112: "n.restUnsigned(x,y)",
}
const operations64: Record<number, string> = {
	126: "multiply64",
	127: "divide64",
	128: "divideUnsigned64",
	129: "rest64",
	130: "restUnsigned64",
}
const shifts64: Record<number, string> = {
	134: "shiftLeft64",
	135: "shiftRight64",
	136: "shiftRightUnsigned64",
	137: "turnLeft64",
}
const floatOperations = [
	"(x+y)",
	"(x-y)",
	"(x*y)",
	"(x/y)",
	"min(x,y)",
	"max(x,y)",
	"n.withSign(x,y)",
]
const floatFunctions = [
	"abs(x)",
	"(-x)",
	"ceil(x)",
	"floor(x)",
	"trunc(x)",
	"n.nearest(x)",
	"sqrt(x)",
]

/** The result of each conversion, its operand, and the code. */
const conversions: Record<number, readonly [ValueType, string]> = {
	168: ["i32", "n.whole(x,-2147483648,2147483647)"],
	169: ["i32", "n.whole(x,0,4294967295)"],
	170: ["i32", "n.whole(x,-2147483648,2147483647)"],
	171: ["i32", "n.whole(x,0,4294967295)"],
	174: ["i64", "n.whole64(x)"],
	175: ["i64", "n.wholeUnsigned64(x)"],
	176: ["i64", "n.whole64(x)"],
	177: ["i64", "n.wholeUnsigned64(x)"],
	178: ["f32", "fround(x)"],
	179: ["f32", "fround(x>>>0)"],
	180: ["f32", "n.float32Of(x,X)"],
	181: ["f32", "n.float32OfUnsigned(x,X)"],
	182: ["f32", "fround(x)"],
	183: ["f64", "x"],
	184: ["f64", "(x>>>0)"],
	185: ["f64", "n.float64Of(x,X)"],
	186: ["f64", "n.float64OfUnsigned(x,X)"],
	187: ["f64", "x"],
	188: ["i32", "n.bitsOfFloat32(x)"],
	189: ["i64", "n.bitsOfFloat64(x)"],
	190: ["f32", "n.float32OfBits(x)"],
	191: ["f64", "n.float64OfBits(x,X)"],
}
const cutting: readonly (readonly [ValueType, string])[] = [
	["i32", "n.wholeWithin(x,-2147483648,2147483647)"],
	["i32", "n.wholeWithin(x,0,4294967295)"],
	["i32", "n.wholeWithin(x,-2147483648,2147483647)"],
	["i32", "n.wholeWithin(x,0,4294967295)"],
	["i64", "n.wholeWithin64(x)"],
	["i64", "n.wholeWithinUnsigned64(x)"],
	["i64", "n.wholeWithin64(x)"],
	["i64", "n.wholeWithinUnsigned64(x)"],
]

const loads: Record<number, readonly [ValueType, string]> = {
	40: ["i32", "getInt32"],
	42: ["f32", "getFloat32"],
	43: ["f64", "getFloat64"],
	44: ["i32", "getInt8"],
	45: ["i32", "getUint8"],
	46: ["i32", "getInt16"],
	47: ["i32", "getUint16"],
	48: ["i64", "getInt8"],
	49: ["i64", "getUint8"],
	50: ["i64", "getInt16"],
	51: ["i64", "getUint16"],
	52: ["i64", "getInt32"],
	53: ["i64", "getInt32"],
}
const signedLoads64 = new Set([0x30, 0x32, 0x34])
const stores: Record<number, string> = {
	54: "setInt32",
	56: "setFloat32",
	57: "setFloat64",
	58: "setInt8",
	59: "setInt16",
	60: "setInt8",
	61: "setInt16",
	62: "setInt32",
}

export const typeNames = new Map<string, number>()

/** A number for a type of function that is the same in all modules. */
export function typeId(type: FunctionType): number {
	const known = typeNames.get(type.key)
	if (known !== undefined) return known
	typeNames.set(type.key, typeNames.size)
	return typeNames.size - 1
}

/** Writes the JavaScript of one function. */
class Compiler {
	readonly #module: ParsedModule
	readonly #body: FunctionBody
	readonly #reader: Reader
	readonly #code: string[] = []
	readonly #locals: ValueType[]
	readonly #stack: Operand[] = []
	readonly #labels: Label[] = []
	#deepest = 0
	#labelCount = 0
	/** How many blocks have begun in code that never runs. `null` in code that can run. */
	#skipped: number | null = null

	constructor(module: ParsedModule, body: FunctionBody) {
		this.#module = module
		this.#body = body
		this.#reader = new Reader(module.bytes, body.start, body.end)
		this.#locals = [...body.type.parameters]
	}

	compile(): string {
		const reader = this.#reader
		const { parameters, results } = this.#body.type
		const declared: string[] = ["t=0"]
		for (let left = reader.unsigned(); left > 0; left--) {
			const count = reader.unsigned()
			const type = reader.valueType()
			if (this.#locals.length + count > 50_000) throw new CompileError("Too many locals")
			for (let index = 0; index < count; index++) {
				const place = this.#locals.push(type) - 1
				declared.push(`a${place}=${type === "anyfunc" || type === "externref" ? "null" : "0"}`)
				if (type === "i64") declared.push(`b${place}=0`)
			}
		}
		this.#labels.push({ id: 0, kind: "function", height: 0, parameters: [], results })
		while (this.#labels.length > 0) this.#instruction(reader.byte())
		for (let depth = 0; depth < this.#deepest; depth++) declared.push(`s${depth}=0`, `h${depth}=0`)
		const names = parameters.flatMap((type, index) =>
			type === "i64" ? [`a${index}`, `b${index}`] : [`a${index}`],
		)
		return `return function(${names}){var ${declared};${this.#code.join("")}}`
	}

	#emit(code: string): void {
		this.#code.push(code)
	}

	#push(operand: Operand): void {
		this.#stack.push(operand)
		this.#deepest = Math.max(this.#deepest, this.#stack.length)
	}

	#pop(): Operand {
		const operand = this.#stack.pop()
		if (!operand) throw new CompileError(`The stack is empty at ${this.#reader.at}`)
		return operand
	}

	/** Pushes a value that needs no code yet. */
	#later(type: ValueType, low: string, high: string, from: readonly Operand[]): void {
		const reads = new Set(from.flatMap((operand) => [...operand.reads]))
		this.#push({ type, low, high, reads, isSimple: false })
	}

	#slot(type: ValueType, depth: number): Operand {
		const [low, high] = [`s${depth}`, `h${depth}`]
		return { type, low, high, isSimple: true, reads: new Set([low, high]) }
	}

	/** Keeps the values that read these names before the names change. */
	#keep(names: readonly string[], except = -1): void {
		for (const [depth, operand] of this.#stack.entries()) {
			if (depth !== except && names.some((name) => operand.reads.has(name))) this.#settle(depth)
		}
	}

	/** Writes the value at a depth into the variables of that depth. */
	#settle(depth: number): void {
		const operand = this.#stack[depth] as Operand
		const slot = this.#slot(operand.type, depth)
		if (operand.low === slot.low && (operand.type !== "i64" || operand.high === slot.high)) return
		this.#keep([slot.low, slot.high], depth)
		this.#write(slot.low, slot.high, operand)
		this.#stack[depth] = slot
	}

	#write(low: string, high: string, operand: Operand): void {
		if (operand.type !== "i64") this.#emit(`${low}=${operand.low};`)
		else if (operand.reads.has(low)) {
			this.#emit(`t=${operand.low};${high}=${operand.high};${low}=t;`)
		} else this.#emit(`${low}=${operand.low};${high}=${operand.high};`)
	}

	#settleAll(): void {
		for (let depth = 0; depth < this.#stack.length; depth++) this.#settle(depth)
	}

	/** Makes the operands on top cheap to use more than once. */
	#simplify(count: number): void {
		for (let depth = this.#stack.length - count; depth < this.#stack.length; depth++) {
			if (!this.#stack[depth]?.isSimple) this.#settle(depth)
		}
	}

	/** Pushes a value whose code runs now. */
	#now(type: ValueType, write: (low: string, high: string) => string): void {
		const depth = this.#stack.length
		const slot = this.#slot(type, depth)
		this.#keep([slot.low, slot.high])
		this.#emit(write(slot.low, slot.high))
		this.#push(slot)
	}

	#number(type: ValueType, value: number): void {
		const text = Object.is(value, -0) ? "(-0)" : value < 0 ? `(${value})` : `${value}`
		this.#push({ type, low: text, high: "0", constant: value, isSimple: true, reads: nothing })
	}

	#compare(condition: string, from: readonly Operand[]): void {
		this.#later("i32", `(${condition}?1:0)`, "0", from)
		const operand = this.#stack.at(-1) as Operand
		operand.condition = condition
	}

	#condition(operand: Operand): string {
		return operand.condition ?? operand.low
	}

	#address(operand: Operand): string {
		const offset = this.#reader.unsigned()
		if (operand.constant !== undefined) return `${(operand.constant >>> 0) + offset}`
		return offset === 0 ? operand.low : `(${operand.low}>>>0)+${offset}`
	}

	#blockType(): Pick<Label, "parameters" | "results"> {
		const next = this.#reader.bytes[this.#reader.at] as number
		if (next === 0x40) {
			this.#reader.at++
			return { parameters: [], results: [] }
		}
		const type = valueTypes[next as keyof typeof valueTypes]
		if (type) {
			this.#reader.at++
			return { parameters: [], results: [type] }
		}
		const found = this.#module.types[this.#reader.unsigned()]
		if (!found) throw new CompileError(`Unknown block at ${this.#reader.at}`)
		return found
	}

	#begin(kind: Label["kind"], opening: (name: string) => string): void {
		const type = this.#blockType()
		this.#settleAll()
		const id = ++this.#labelCount
		const height = this.#stack.length - type.parameters.length
		this.#labels.push({ id, kind, height, ...type })
		this.#emit(opening(`L${id}`))
	}

	#reset(height: number, types: readonly ValueType[]): void {
		this.#stack.length = height
		for (const type of types) this.#push(this.#slot(type, this.#stack.length))
	}

	#else(): void {
		const label = this.#labels.at(-1) as Label
		if (this.#skipped === null) this.#settleAll()
		this.#skipped = null
		this.#reset(label.height, label.parameters)
		label.kind = "block"
		this.#emit("}else{")
	}

	#end(): void {
		const label = this.#labels.pop() as Label
		const isReachable = this.#skipped === null
		this.#skipped = null
		if (label.kind === "function") {
			if (isReachable) this.#return()
			return
		}
		if (isReachable) this.#settleAll()
		this.#reset(label.height, label.results)
		this.#emit(label.kind === "loop" && isReachable ? `break L${label.id};}` : "}")
	}

	#return(): void {
		const { results } = this.#body.type
		const [first] = results
		if (first === undefined) this.#emit("return;")
		else if (results.length > 1) {
			const values = this.#stack.slice(-results.length)
			const parts = values.flatMap(({ type, low, high }) => (type === "i64" ? [low, high] : [low]))
			this.#emit(`return [${parts}];`)
		} else {
			const { low, high } = this.#stack.at(-1) as Operand
			this.#emit(first === "i64" ? `t=${low};n.high=${high};return t;` : `return ${low};`)
		}
	}

	#jump(depth: number): string {
		const label = this.#labels.at(-1 - depth)
		if (!label) throw new CompileError(`There is no block to leave at ${this.#reader.at}`)
		const start = this.#code.length
		if (label.kind === "function") this.#return()
		else {
			const types = label.kind === "loop" ? label.parameters : label.results
			const from = this.#stack.length - types.length
			for (const [index, type] of types.entries()) {
				const [source, target] = [from + index, label.height + index]
				if (source === target) continue
				this.#emit(`s${target}=s${source};`)
				if (type === "i64") this.#emit(`h${target}=h${source};`)
			}
			this.#emit(`${label.kind === "loop" ? "continue" : "break"} L${label.id};`)
		}
		return this.#code.splice(start).join("")
	}

	#jumpTable(): void {
		const targets = this.#reader.list(() => this.#reader.unsigned())
		const other = this.#reader.unsigned()
		const index = this.#pop()
		this.#settleAll()
		const cases = new Map<number, string>()
		for (const [value, target] of targets.entries()) {
			if (target !== other) cases.set(target, `${cases.get(target) ?? ""}case ${value}:`)
		}
		const jumps = [...cases].map(([target, names]) => `${names}${this.#jump(target)}`)
		this.#emit(`switch(${index.low}){${jumps.join("")}default:${this.#jump(other)}}`)
	}

	#call(type: FunctionType, callee: string): void {
		const count = type.parameters.length
		const from = this.#stack.length - count
		const values = this.#stack.splice(from, count)
		const parts = values.flatMap((it) => (it.type === "i64" ? [it.low, it.high] : [it.low]))
		const [first] = type.results
		if (first === undefined) this.#emit(`${callee}(${parts});`)
		else if (type.results.length === 1) {
			this.#now(first, (low, high) =>
				first === "i64"
					? `${low}=${callee}(${parts});${high}=n.high;`
					: `${low}=${callee}(${parts});`,
			)
		} else {
			// The arguments may read the variables that the results go to.
			this.#emit(`t=${callee}(${parts});`)
			let index = 0
			for (const result of type.results) {
				this.#now(result, (low, high) =>
					result === "i64"
						? `${low}=t[${index++}];${high}=t[${index++}];`
						: `${low}=t[${index++}];`,
				)
			}
		}
	}

	#instruction(code: number): void {
		if (this.#skipped !== null) this.#skip(code, this.#skipped)
		else this.#run(code)
	}

	#skip(code: number, depth: number): void {
		if (code === 0x02 || code === 0x03 || code === 0x04) {
			this.#blockType()
			this.#skipped = depth + 1
		} else if (code === 0x0b) {
			if (depth === 0) this.#end()
			else this.#skipped = depth - 1
		} else if (code === 0x05) {
			if (depth === 0) this.#else()
		} else this.#skipImmediates(code)
	}

	#skipImmediates(code: number): void {
		const reader = this.#reader
		if (code === 0x0e) {
			reader.list(() => reader.unsigned())
			reader.unsigned()
		} else if (code === 0x1c) reader.list(() => reader.byte())
		else if (code === 0x42) reader.signed64()
		else if (code === 0x43) reader.take(4)
		else if (code === 0x44) reader.take(8)
		else if (code === 0x11 || (code >= 0x28 && code <= 0x3e)) {
			reader.unsigned()
			reader.unsigned()
		} else if (code === 0xfc) {
			const kind = reader.unsigned()
			if (kind >= 8) reader.unsigned()
			if (kind === 8 || kind === 10 || kind === 12 || kind === 14) reader.unsigned()
		} else if (
			code === 0x0c ||
			code === 0x0d ||
			code === 0x10 ||
			(code >= 0x20 && code <= 0x26) ||
			(code >= 0x3f && code <= 0x41) ||
			code === 0xd0 ||
			code === 0xd2
		) {
			reader.unsigned()
		}
	}

	#run(code: number): void {
		const reader = this.#reader
		switch (code) {
			case 0x00:
				this.#emit('n.trap("unreachable");')
				this.#skipped = 0
				return
			case 0x01:
				return
			case 0x02:
				this.#begin("block", (name) => `${name}:{`)
				return
			case 0x03:
				this.#begin("loop", (name) => `${name}:for(;;){`)
				return
			case 0x04: {
				const condition = this.#condition(this.#pop())
				this.#begin("if", (name) => `${name}:if(${condition}){`)
				return
			}
			case 0x05:
				this.#else()
				return
			case 0x0b:
				this.#end()
				return
			case 0x0c: {
				this.#settleAll()
				this.#emit(this.#jump(reader.unsigned()))
				this.#skipped = 0
				return
			}
			case 0x0d: {
				const condition = this.#condition(this.#pop())
				this.#settleAll()
				this.#emit(`if(${condition}){${this.#jump(reader.unsigned())}}`)
				return
			}
			case 0x0e:
				this.#jumpTable()
				this.#skipped = 0
				return
			case 0x0f:
				this.#return()
				this.#skipped = 0
				return
			case 0x10: {
				const index = reader.unsigned()
				this.#call(this.#module.functionTypes[index] as FunctionType, `m.functions[${index}]`)
				return
			}
			case 0x11: {
				const type = this.#module.types[reader.unsigned()] as FunctionType
				const table = reader.unsigned()
				const { low } = this.#pop()
				this.#call(type, `m.target(${table},${low},${typeId(type)}).run`)
				return
			}
			case 0x1a:
				this.#pop()
				return
			case 0x1b:
			case 0x1c: {
				if (code === 0x1c) reader.list(() => reader.byte())
				if (this.#stack.at(-2)?.type === "i64") this.#simplify(1)
				const choice = this.#pop()
				const other = this.#pop()
				const one = this.#pop()
				const either = (one: string, other: string) =>
					`(${this.#condition(choice)}?${one}:${other})`
				const low = either(one.low, other.low)
				this.#later(one.type, low, either(one.high, other.high), [one, other, choice])
				return
			}
			case 0x20:
			case 0x21:
			case 0x22:
				this.#local(code, reader.unsigned())
				return
			case 0x23: {
				const index = reader.unsigned()
				const type = this.#module.globalTypes[index]?.value ?? "i32"
				this.#now(type, (low, high) =>
					type === "i64"
						? `t=m.globals[${index}];${low}=t.low;${high}=t.high;`
						: `${low}=m.globals[${index}].low;`,
				)
				return
			}
			case 0x24: {
				const cell = `m.globals[${reader.unsigned()}]`
				const { type, low, high } = this.#pop()
				this.#emit(
					type === "i64" ? `t=${cell};t.low=${low};t.high=${high};` : `${cell}.low=${low};`,
				)
				return
			}
			case 0x25: {
				const table = reader.unsigned()
				const { low: index } = this.#pop()
				const type = this.#elementOf(table)
				this.#now(type, (low) => `${low}=m.tables[${table}].item(${index});`)
				return
			}
			case 0x26: {
				const table = reader.unsigned()
				const value = this.#pop()
				const index = this.#pop()
				this.#emit(`m.tables[${table}].put(${index.low},${value.low});`)
				return
			}
			case 0x3f:
				reader.byte()
				this.#now("i32", (low) => `${low}=v.pages;`)
				return
			case 0x40: {
				reader.byte()
				const { low: pages } = this.#pop()
				this.#now("i32", (low) => `${low}=v.widen(${pages}>>>0);`)
				return
			}
			case 0x41:
				this.#number("i32", reader.signed())
				return
			case 0x42: {
				const { low, high } = reader.signed64()
				this.#number("i64", low)
				const operand = this.#stack.at(-1) as Operand
				operand.high = high < 0 ? `(${high})` : `${high}`
				return
			}
			case 0x43:
				this.#number("f32", reader.float32())
				return
			case 0x44:
				this.#number("f64", reader.float64())
				return
			case 0xd0:
				this.#push({
					type: reader.valueType(),
					low: "null",
					high: "0",
					isSimple: true,
					reads: nothing,
				})
				return
			case 0xd1: {
				const value = this.#pop()
				this.#compare(`${value.low}===null`, [value])
				return
			}
			case 0xd2: {
				const index = reader.unsigned()
				this.#now("anyfunc", (low) => `${low}=m.reference(${index});`)
				return
			}
			case 0xfc:
				this.#bulk(reader.unsigned())
				return
			default:
				if (code >= 0x28 && code <= 0x35) this.#load(code)
				else if (code >= 0x36 && code <= 0x3e) this.#store(code)
				else if (code >= 0x45 && code <= 0xc4) this.#numeric(code)
				else throw new CompileError(`Unknown instruction 0x${code.toString(16)} at ${reader.at}`)
		}
	}

	#elementOf(table: number): ValueType {
		const imported = this.#module.imports.flatMap((it) => (it.kind === "table" ? [it.type] : []))
		return [...imported, ...this.#module.tables][table]?.element ?? "externref"
	}

	#local(code: number, index: number): void {
		const type = this.#locals[index]
		if (!type) throw new CompileError(`There is no local ${index}`)
		const [low, high] = [`a${index}`, `b${index}`]
		if (code !== 0x20) {
			const value = this.#pop()
			this.#keep([low, high])
			this.#write(low, high, value)
		}
		if (code !== 0x21) {
			this.#push({ type, low, high, isSimple: true, reads: new Set([low, high]) })
		}
	}

	#load(code: number): void {
		this.#reader.unsigned()
		const address = this.#address(this.#pop())
		if (code === 0x29) {
			this.#now(
				"i64",
				(low, high) =>
					`t=${address};${low}=v.view.getInt32(t,true);${high}=v.view.getInt32(t+4,true);`,
			)
			return
		}
		const [type, method] = loads[code] as readonly [ValueType, string]
		this.#now(type, (low, high) => {
			const read = `${low}=v.view.${method}(${address},true);`
			if (type !== "i64") return read
			return `${read}${high}=${signedLoads64.has(code) ? `${low}>>31` : "0"};`
		})
	}

	#store(code: number): void {
		this.#reader.unsigned()
		const value = this.#pop()
		const address = this.#address(this.#pop())
		if (code === 0x37) {
			this.#emit(
				`t=${address};v.view.setInt32(t+4,${value.high},true);v.view.setInt32(t,${value.low},true);`,
			)
		} else this.#emit(`v.view.${stores[code]}(${address},${value.low},true);`)
	}

	#convert(type: ValueType, code: string): void {
		const { low, high } = this.#pop()
		const text = code.replace(/x/gi, (letter) => (letter === "x" ? low : high))
		this.#now(type, (low, high) => `${low}=${text};${type === "i64" ? `${high}=n.high;` : ""}`)
	}

	#pair(code: string, one: Operand, other: Operand): string {
		return code.replace(/\b[xy]\b/g, (letter) => (letter === "x" ? one.low : other.low))
	}

	#numeric(code: number): void {
		if (code === 0x45) {
			const value = this.#pop()
			this.#compare(value.condition ? `!(${value.condition})` : `${value.low}===0`, [value])
		} else if (code <= 0x4f) {
			const other = this.#pop()
			const one = this.#pop()
			this.#compare(this.#pair(comparisons[code] as string, one, other), [one, other])
		} else if (code <= 0x5a) this.#compare64(code)
		else if (code <= 0x66) {
			const other = this.#pop()
			const one = this.#pop()
			const condition = floatComparisons[(code - 0x5b) % 6] as string
			this.#compare(this.#pair(condition, one, other), [one, other])
		} else if (code <= 0x78) this.#integer(code)
		else if (code <= 0x8a) this.#integer64(code)
		else if (code <= 0xa6) this.#float(code)
		else if (code === 0xa7) {
			const value = this.#pop()
			this.#later("i32", value.low, "0", [value])
		} else if (code === 0xac || code === 0xad) {
			if (code === 0xac) this.#simplify(1)
			const value = this.#pop()
			this.#later("i64", value.low, code === 0xac ? `(${value.low}>>31)` : "0", [value])
		} else if (code <= 0xbf) {
			const [type, text] = conversions[code] as readonly [ValueType, string]
			this.#convert(type, text)
		} else if (code <= 0xc1) {
			const value = this.#pop()
			const by = code === 0xc0 ? 24 : 16
			this.#later("i32", `(${value.low}<<${by}>>${by})`, "0", [value])
		} else {
			const by = { 194: 24, 195: 16, 196: 0 }[code]
			const { low: value } = this.#pop()
			this.#now("i64", (low, high) => `${low}=${value}<<${by}>>${by};${high}=${low}>>31;`)
		}
	}

	#compare64(code: number): void {
		if (code === 0x50) {
			const value = this.#pop()
			this.#compare(`(${value.low}|${value.high})===0`, [value])
			return
		}
		if (code > 0x52) this.#simplify(2)
		const other = this.#pop()
		const one = this.#pop()
		if (code === 0x51 || code === 0x52) {
			const same = `${one.low}===${other.low}&&${one.high}===${other.high}`
			this.#compare(code === 0x51 ? same : `!(${same})`, [one, other])
			return
		}
		const sign = ["<", "<", ">", ">", "<=", "<=", ">=", ">="][code - 0x53] as string
		const cut = (code - 0x53) % 2 === 0 ? "" : ">>>0"
		const strict = sign[0]
		this.#compare(
			`(${one.high}${cut}${strict}${other.high}${cut}||${one.high}===${other.high}&&${one.low}>>>0${sign}${other.low}>>>0)`,
			[one, other],
		)
	}

	#integer(code: number): void {
		if (code <= 0x69) {
			const value = this.#pop()
			const name = ["clz32", "n.trailingZeros", "n.ones"][code - 0x67]
			this.#later("i32", `${name}(${value.low})`, "0", [value])
			return
		}
		if (code >= 0x77) this.#simplify(2)
		const other = this.#pop()
		const one = this.#pop()
		if (code === 0x77 || code === 0x78) {
			const [left, right] = code === 0x77 ? ["<<", ">>>"] : [">>>", "<<"]
			const text = `(${one.low}${left}${other.low}|${one.low}${right}-${other.low})`
			this.#later("i32", text, "0", [one, other])
			return
		}
		const trapping = trappingOperations[code]
		if (trapping) {
			const text = this.#pair(trapping, one, other)
			this.#now("i32", (low) => `${low}=${text};`)
		} else {
			this.#later("i32", this.#pair(operations[code] as string, one, other), "0", [one, other])
		}
	}

	#integer64(code: number): void {
		if (code <= 0x7b) {
			const value = this.#pop()
			const count = {
				121: `n.leadingZeros64(${value.low},${value.high})`,
				122: `n.trailingZeros64(${value.low},${value.high})`,
				123: `(n.ones(${value.low})+n.ones(${value.high}))`,
			}[code] as string
			this.#later("i64", count, "0", [value])
			return
		}
		if (code === 0x7c || code === 0x7d) {
			this.#simplify(2)
			const other = this.#pop()
			const one = this.#pop()
			const text =
				code === 0x7c
					? [`${one.low}+${other.low}`, `${one.high}+${other.high}+(t>>>0<${one.low}>>>0?1:0)`]
					: [
							`${one.low}-${other.low}`,
							`${one.high}-${other.high}-(${one.low}>>>0<${other.low}>>>0?1:0)`,
						]
			this.#now("i64", (low, high) => `t=${text[0]}|0;${high}=${text[1]}|0;${low}=t;`)
			return
		}
		if (code >= 0x83 && code <= 0x85) {
			const sign = ["&", "|", "^"][code - 0x83]
			const other = this.#pop()
			const one = this.#pop()
			const [low, high] = [`(${one.low}${sign}${other.low})`, `(${one.high}${sign}${other.high})`]
			this.#later("i64", low, high, [one, other])
			return
		}
		const shift = shifts64[code] ?? (code === 0x8a ? "turnLeft64" : undefined)
		const constant = this.#stack.at(-1)?.constant
		if (shift && constant !== undefined && code <= 0x88) {
			this.#shiftBy(code, constant & 63)
			return
		}
		const other = this.#pop()
		const one = this.#pop()
		const by = code === 0x8a ? `-${other.low}` : other.low
		const text = shift
			? `n.${shift}(${one.low},${one.high},${by})`
			: `n.${operations64[code]}(${one.low},${one.high},${other.low},${other.high})`
		this.#now("i64", (low, high) => `${low}=${text};${high}=n.high;`)
	}

	#shiftBy(code: number, by: number): void {
		this.#pop()
		if (by === 0) return
		this.#simplify(1)
		const value = this.#pop()
		const { low, high } = value
		const isLong = by >= 32
		const rest = by - 32
		let text: readonly [string, string]
		if (code === 0x86) {
			text = isLong
				? ["0", `(${low}<<${rest})`]
				: [`(${low}<<${by})`, `(${high}<<${by}|${low}>>>${-rest})`]
		} else if (code === 0x87) {
			text = isLong
				? [`(${high}>>${rest})`, `(${high}>>31)`]
				: [`(${low}>>>${by}|${high}<<${-rest})`, `(${high}>>${by})`]
		} else {
			text = isLong
				? [`(${high}>>>${rest}|0)`, "0"]
				: [`(${low}>>>${by}|${high}<<${-rest})`, `(${high}>>>${by}|0)`]
		}
		this.#later("i64", text[0], text[1], [value])
	}

	#float(code: number): void {
		const isSingle = code <= 0x98
		const type = isSingle ? "f32" : "f64"
		const kind = code - (isSingle ? 0x8b : 0x99)
		const rounded = (text: string) => (isSingle ? `fround(${text})` : text)
		if (kind < 7) {
			const value = this.#pop()
			const text = (floatFunctions[kind] as string).replace("(x)", `(${value.low})`)
			this.#later(type, rounded(text.replace("(-x)", `(-${value.low})`)), "0", [value])
			return
		}
		const other = this.#pop()
		const one = this.#pop()
		const text = this.#pair(floatOperations[kind - 7] as string, one, other)
		this.#later(type, rounded(text), "0", [one, other])
	}

	#bulk(code: number): void {
		const reader = this.#reader
		if (code < 8) {
			const [type, text] = cutting[code] as readonly [ValueType, string]
			this.#convert(type, text)
			return
		}
		const three = (call: string) => {
			const [one, two, last] = this.#stack.splice(-3)
			this.#emit(`${call}${one?.low},${two?.low},${last?.low});`)
		}
		switch (code) {
			case 8: {
				const segment = reader.unsigned()
				reader.byte()
				three(`m.fillFromData(${segment},`)
				return
			}
			case 9:
				this.#emit(`m.dropData(${reader.unsigned()});`)
				return
			case 10:
				reader.take(2)
				three("v.copy(")
				return
			case 11:
				reader.byte()
				three("v.fill(")
				return
			case 12: {
				const segment = reader.unsigned()
				three(`m.fillFromElements(${reader.unsigned()},${segment},`)
				return
			}
			case 13:
				this.#emit(`m.dropElements(${reader.unsigned()});`)
				return
			case 14: {
				const target = reader.unsigned()
				three(`m.copyTable(${target},${reader.unsigned()},`)
				return
			}
			case 15: {
				const table = reader.unsigned()
				const count = this.#pop()
				const value = this.#pop()
				this.#now("i32", (low) => `${low}=m.tables[${table}].widen(${count.low}>>>0,${value.low});`)
				return
			}
			case 16: {
				const table = reader.unsigned()
				this.#now("i32", (low) => `${low}=m.tables[${table}].items.length;`)
				return
			}
			case 17:
				three(`m.tables[${reader.unsigned()}].fill(`)
				return
			default:
				throw new CompileError(`Unknown instruction 0xfc ${code} at ${reader.at}`)
		}
	}
}

/** The JavaScript of a function, whose variables `m`, `v` and `n` are the instance, its memory and
 * `numbers`. */
export function compileFunction(module: ParsedModule, body: FunctionBody): string {
	return new Compiler(module, body).compile()
}
