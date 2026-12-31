import { DOMException } from "./exception"

const whitespace = /[\t\n\f\r ]+/

export function splitTokens(value: string | null): string[] {
	return value ? value.split(whitespace).filter(Boolean) : []
}

export class DOMTokenList {
	readonly $read: () => string | null
	readonly $write: (value: string) => void
	$source: string | null = null
	$tokens: string[] = []

	constructor(read: () => string | null, write: (value: string) => void) {
		this.$read = read
		this.$write = write
	}

	get $current(): string[] {
		const source = this.$read()
		if (source !== this.$source) {
			this.$source = source
			this.$tokens = [...new Set(splitTokens(source))]
		}
		return this.$tokens
	}

	get length(): number {
		return this.$current.length
	}

	get value(): string {
		return this.$read() ?? ""
	}

	set value(value: string) {
		this.$write(`${value}`)
	}

	item(index: number): string | null {
		return this.$current[index] ?? null
	}

	contains(token: string): boolean {
		return this.$current.includes(token)
	}

	add(...tokens: string[]): void {
		const added = tokens.map(checkToken).filter((token) => !this.contains(token))
		if (added.length > 0) this.$write([...this.$current, ...new Set(added)].join(" "))
	}

	remove(...tokens: string[]): void {
		for (const token of tokens) checkToken(token)
		const kept = this.$current.filter((token) => !tokens.includes(token))
		if (kept.length !== this.$current.length) this.$write(kept.join(" "))
	}

	toggle(token: string, force?: boolean): boolean {
		const present = this.contains(checkToken(token))
		const wanted = force ?? !present
		if (wanted !== present) {
			if (wanted) this.add(token)
			else this.remove(token)
		}
		return wanted
	}

	replace(token: string, replacement: string): boolean {
		checkToken(token)
		checkToken(replacement)
		if (!this.contains(token)) return false
		this.$write(
			[...new Set(this.$current.map((item) => (item === token ? replacement : item)))].join(" "),
		)
		return true
	}

	forEach(callback: (token: string, index: number, list: DOMTokenList) => void): void {
		this.$current.forEach((token, index) => {
			callback(token, index, this)
		})
	}

	entries(): IterableIterator<[number, string]> {
		return this.$current.entries()
	}

	keys(): IterableIterator<number> {
		return this.$current.keys()
	}

	values(): IterableIterator<string> {
		return this.$current.values()
	}

	[Symbol.iterator](): IterableIterator<string> {
		return this.$current.values()
	}

	toString(): string {
		return this.value
	}
}

function checkToken(token: string): string {
	const text = `${token}`
	if (text === "") throw new DOMException("The token must not be empty", "SyntaxError")
	if (whitespace.test(text)) {
		throw new DOMException(`"${text}" contains whitespace`, "InvalidCharacterError")
	}
	return text
}
