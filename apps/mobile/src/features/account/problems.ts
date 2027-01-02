import { cleanErrorMessage } from "@/features/vault/vaultErrors"
import { CoreProblem } from "@/platform/core"
import { getErrorMessage } from "@/utils/reportAppError"

/** What to tell the person about a call that failed. */
export function describeProblem(error: unknown): string {
	if (!(error instanceof CoreProblem)) return cleanErrorMessage(getErrorMessage(error))
	switch (error.kind) {
		case "badAddress":
			return "Enter the address of a Pitaya server, such as https://notes.example.org."
		case "offline":
			return "The server didn't answer. Check the address and your connection."
		case "busy":
			return "The server is busy. Try again in a moment."
		case "signedOut":
			return "Your session has ended. Sign in again."
		case "signInExpired":
			return "This sign-in has expired. Start again."
		case "wrongPassword":
		case "wrongRecoveryKey":
			return "This is not the password or the recovery key of the account."
		case "keysLocked":
			return "Unlock your private vaults on this device first."
		case "noAccess":
			return "You don't have access to this."
		case "tooManyVaults":
			return "Your account has as many vaults on the server as it can have."
		case "tooManyDevices":
			return "Your account has too many devices. Remove one on the account page."
		case "serverTooOld":
			return "This server is too old for this version of Pitaya."
		case "notFound":
			return "This no longer exists on the server."
		default:
			return cleanErrorMessage(error.message)
	}
}
