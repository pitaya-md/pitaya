const legacyCodes: Record<string, number> = {
	HierarchyRequestError: 3,
	NotFoundError: 8,
	NotSupportedError: 9,
	InvalidStateError: 11,
	SyntaxError: 12,
	InvalidAccessError: 15,
	TimeoutError: 23,
	AbortError: 20,
	DataCloneError: 25,
}

export class DOMException extends Error {
	readonly code: number

	constructor(message = "", name = "Error") {
		super(message)
		this.name = name
		this.code = legacyCodes[name] ?? 0
	}
}
