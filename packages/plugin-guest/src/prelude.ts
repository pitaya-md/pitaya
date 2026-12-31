function extend(target: object, members: object): void {
	for (const [name, value] of Object.entries(members)) {
		if (name in target) continue
		Object.defineProperty(target, name, { value, configurable: true, writable: true })
	}
}

/**
 * The Annex B method that Hermes lacks. The other `RegExp` methods read `exec`, `flags` and
 * `lastIndex` from the object, so they see the new pattern.
 */
function compileRegExp(this: RegExp, pattern: string | RegExp, flags?: string): RegExp {
	const compiled = new RegExp(pattern, flags)
	const expression = this
	const members: Record<string, unknown> = {
		exec(text: string) {
			compiled.lastIndex = expression.lastIndex
			const match = compiled.exec(text)
			expression.lastIndex = compiled.lastIndex
			return match
		},
		source: compiled.source,
		flags: compiled.flags,
		global: compiled.global,
		ignoreCase: compiled.ignoreCase,
		multiline: compiled.multiline,
		sticky: compiled.sticky,
		unicode: compiled.unicode,
	}
	for (const [name, value] of Object.entries(members)) {
		Object.defineProperty(this, name, { value, configurable: true })
	}
	this.lastIndex = 0
	return this
}

/** Installs the ECMAScript prototype helpers that Obsidian declares as global interface extensions. */
export function installLanguageExtensions(): void {
	extend(Object, {
		isEmpty(object: object) {
			for (const key in object) if (Object.hasOwn(object, key)) return false
			return true
		},
		each(
			object: Record<string, unknown>,
			callback: (value: unknown, key: string) => unknown,
			context?: unknown,
		) {
			for (const key of Object.keys(object)) {
				if (callback.call(context, object[key], key) === false) return false
			}
			return true
		},
	})
	extend(Array, {
		combine: (arrays: unknown[][]) => arrays.flat(),
	})
	extend(Array.prototype, {
		first(this: unknown[]) {
			return this[0]
		},
		last(this: unknown[]) {
			return this[this.length - 1]
		},
		contains(this: unknown[], item: unknown) {
			return this.includes(item)
		},
		remove(this: unknown[], item: unknown) {
			for (let index = this.length - 1; index >= 0; index--) {
				if (this[index] === item) this.splice(index, 1)
			}
		},
		shuffle(this: unknown[]) {
			for (let index = this.length - 1; index > 0; index--) {
				const other = Math.floor(Math.random() * (index + 1))
				const item = this[index]
				this[index] = this[other]
				this[other] = item
			}
			return this
		},
		unique(this: unknown[]) {
			return [...new Set(this)]
		},
	})
	extend(Math, {
		clamp: (value: number, min: number, max: number) => Math.min(Math.max(value, min), max),
		square: (value: number) => value * value,
	})
	extend(String, { isString: (value: unknown) => typeof value === "string" })
	extend(String.prototype, {
		contains(this: string, text: string) {
			return this.includes(text)
		},
		format(this: string, ...values: string[]) {
			return this.replace(/\{(\d+)\}/g, (match, index) => values[Number(index)] ?? match)
		},
	})
	extend(RegExp.prototype, { compile: compileRegExp })
	extend(Number, { isNumber: (value: unknown) => typeof value === "number" })
}
