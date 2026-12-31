import { HostError } from "./client"
import type { GuestFailure } from "./host"
import { MissingApiError, reportMissing, takeLastMissing } from "./missing"

const unknownGlobal = /^Property '([^']+)' doesn't exist$/

const attributed = new WeakMap<Error, string | null>()

/**
 * Ties an error to the last missing API that the plugin touched. Call it before other plugin code
 * runs, such as the cleanup after the error.
 */
export function attribute(error: unknown): void {
	if (error instanceof Error && !attributed.has(error)) attributed.set(error, missingApiOf(error))
}

function missingApiOf(error: Error): string | null {
	if (error instanceof MissingApiError) return error.api
	const name = unknownGlobal.exec(error.message)?.[1]
	if (error.name === "ReferenceError" && name) {
		reportMissing(`window.${name}`)
		return `window.${name}`
	}
	return error instanceof TypeError ? takeLastMissing() : null
}

export function describeFailure(error: unknown): GuestFailure {
	if (!(error instanceof Error)) {
		return { name: "Error", message: String(error), stack: null, missingApi: null }
	}
	attribute(error)
	return {
		name: error instanceof HostError ? `${error.name} (${error.code})` : error.name,
		message: error.message,
		stack: error.stack ?? null,
		missingApi: attributed.get(error) ?? null,
	}
}
