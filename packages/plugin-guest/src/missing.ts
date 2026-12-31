type Reporter = (api: string) => void

const reported = new Set<string>()
const prototypeNames = new WeakMap<object, string>()
let reporter: Reporter = () => {}
let lastMissing: string | null = null

export class MissingApiError extends Error {
	constructor(readonly api: string) {
		super(`${api} is not available in Pitaya`)
		this.name = "MissingApiError"
	}
}

export function setMissingReporter(next: Reporter): void {
	reporter = next
}

export function reportMissing(api: string): void {
	lastMissing = api
	if (reported.has(api)) return
	reported.add(api)
	reporter(api)
}

export function takeLastMissing(): string | null {
	const api = lastMissing
	lastMissing = null
	return api
}

export function missingApi(api: string): MissingApiError {
	reportMissing(api)
	return new MissingApiError(api)
}

/** A value that can be read, destructured and extended, and that throws by name once it is used. */
export function missingValue(api: string): never {
	const target = function missing() {}
	// Code that walks an object's own members would otherwise follow `name` for ever.
	Reflect.deleteProperty(target, "name")
	Reflect.deleteProperty(target, "length")
	return new Proxy(target, {
		get(_, key) {
			if (key === "prototype") return target.prototype
			if (typeof key === "symbol" || key === "then" || key === "__esModule") return undefined
			const member = `${api}.${key}`
			reportMissing(member)
			return missingValue(member)
		},
		apply() {
			throw missingApi(api)
		},
		construct() {
			throw missingApi(api)
		},
	}) as never
}

/** A module whose known members work and whose other members are `missingValue`s. */
export function partialModule<Members extends object>(name: string, members: Members): Members {
	return new Proxy(members, {
		get(target, key) {
			if (key in target || typeof key === "symbol") return Reflect.get(target, key)
			if (key === "then" || key === "__esModule" || key === "default") return undefined
			reportMissing(`${name}.${key}`)
			return missingValue(`${name}.${key}`)
		},
	})
}

/** An object that reports the members it does not have and reads them as `undefined`. */
export function partialRecord(name: string, members: Record<string, unknown> = {}) {
	return new Proxy(members, {
		get(target, key) {
			if (typeof key === "string" && !(key in target)) reportMissing(`${name}.${key}`)
			return Reflect.get(target, key)
		},
	})
}

/** The first name wins, so a singleton keeps `app.vault` when its class is exported as `Vault`. */
export function nameApi(target: object, name: string): void {
	if (!prototypeNames.has(target)) prototypeNames.set(target, name)
}

function apiName(receiver: unknown): string {
	let current = receiver as object | null
	while (current) {
		const name = prototypeNames.get(current)
		if (name) return name
		current = Object.getPrototypeOf(current)
	}
	return "Object"
}

/**
 * Puts a reporter at the end of a prototype chain. It only runs for names that nothing else on the
 * chain defines, so existing members keep their cost and `in` checks keep their answer.
 */
export function missingMemberTrap(isKnown: (name: string, api: string) => boolean): object {
	return new Proxy(Object.create(Object.prototype) as object, {
		get(target, key, receiver) {
			if (typeof key === "symbol" || key in target) return Reflect.get(target, key, receiver)
			const api = apiName(receiver)
			if (key !== "then" && key !== "toJSON" && !key.startsWith("__") && isKnown(key, api))
				reportMissing(`${api}.${key}`)
			return undefined
		},
	})
}
