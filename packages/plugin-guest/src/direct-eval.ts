const GIVE_UP_AFTER = 100
const statement = /^(?:\{|(?:async\s+)?function\b|class\b)/
const continuation = /^(?:[([`+\-*/%,.<>=&|^?:]|in\b|instanceof\b)/

function compile(body: string): (() => unknown) | null {
	try {
		return new Function(body) as () => unknown
	} catch (error) {
		if (error instanceof SyntaxError) return null
		throw error
	}
}

/** A function returns nothing by itself, and `eval` gives the value of its last expression. */
function returningLastValue(script: string): (() => unknown) | null {
	const code = script.replace(/[\s;]+$/, "")
	let tries = 0
	for (let end = code.length - 1; end >= -1 && tries < GIVE_UP_AFTER; end--) {
		const before = code[end]
		if (end >= 0 && before !== ";" && before !== "\n" && before !== "}") continue
		const last = code.slice(end + 1).trim()
		if (!last || statement.test(last)) continue
		if (before !== ";" && end >= 0 && continuation.test(last)) continue
		tries++
		const head = code.slice(0, end + 1)
		const found = compile(`${head}\nreturn (${last}\n)`)
		// What follows a comment on its line belongs to the comment.
		if (found && (end < 0 || before === "\n" || !compile(`${head} )`))) return found
	}
	return null
}

/**
 * Runs a script with the `this` of the place that evaluates it, which the engine does only for the
 * global object. The script does not see the variables of that place.
 */
function evalIn(self: unknown, script: unknown): unknown {
	if (typeof script !== "string") return script
	const isGlobal = self === undefined || self === globalThis
	const run = isGlobal ? null : (returningLastValue(script) ?? compile(script))
	// biome-ignore lint/security/noGlobalEval: a plugin asked for it, and it throws its syntax errors
	return run ? run.call(self as never) : globalThis.eval(script)
}

/** The host writes `$evalIn(this, script)` where the bundle of a plugin has `eval(script)`. */
export function installDirectEval(): void {
	Object.defineProperty(globalThis, "$evalIn", { value: evalIn })
}
