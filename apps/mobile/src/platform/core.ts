import { PitayaCore, type PitayaCoreModule, type Problem } from "../../modules/pitaya-core"

const problems: ReadonlySet<string> = new Set<Problem>([
	"badAddress",
	"offline",
	"busy",
	"signedOut",
	"signInExpired",
	"wrongPassword",
	"wrongRecoveryKey",
	"keysLocked",
	"noAccess",
	"planLimit",
	"tooManyVaults",
	"tooManyDevices",
	"serverTooOld",
	"notFound",
	"missing",
	"alreadyExists",
	"vault",
	"other",
])

/** Why the core could not do what it was asked. */
export class CoreProblem extends Error {
	constructor(
		readonly kind: Problem,
		message: string,
	) {
		super(message)
		this.name = "CoreProblem"
	}
}

/** What Expo puts before the message of the core on Android. */
const expoPrefix = /^[\s\S]*?→ Caused by: /u

function toProblem(error: unknown): CoreProblem {
	const { code, message } = error as { code?: unknown; message?: unknown }
	const kind = typeof code === "string" && problems.has(code) ? (code as Problem) : "other"
	return new CoreProblem(
		kind,
		(typeof message === "string" ? message : String(error)).replace(expoPrefix, ""),
	)
}

/** Expo Go does not have the core. */
export const hasCore = PitayaCore !== null

function installedCore(): PitayaCoreModule {
	if (!PitayaCore) throw new CoreProblem("other", "This needs the Pitaya app, not Expo Go.")
	return PitayaCore
}

export async function askCore<T>(ask: (core: PitayaCoreModule) => Promise<T>): Promise<T> {
	const core = installedCore()
	try {
		return await ask(core)
	} catch (error) {
		throw toProblem(error)
	}
}

/** For what the core answers at once. */
export function askCoreNow<T>(ask: (core: PitayaCoreModule) => T): T {
	const core = installedCore()
	try {
		return ask(core)
	} catch (error) {
		throw toProblem(error)
	}
}
