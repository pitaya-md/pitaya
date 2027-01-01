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
	return new CoreProblem(kind, (typeof message === "string" ? message : String(error)).replace(expoPrefix, ""))
}

/** Expo Go does not have the core. */
export const hasCore = PitayaCore !== null

export async function askCore<T>(ask: (core: PitayaCoreModule) => Promise<T>): Promise<T> {
	if (!PitayaCore) throw new CoreProblem("other", "This needs the Pitaya app, not Expo Go.")
	try {
		return await ask(PitayaCore)
	} catch (error) {
		throw toProblem(error)
	}
}
