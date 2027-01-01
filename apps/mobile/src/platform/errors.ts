import { CoreProblem } from "./core"

export class MobilePathNotFoundError extends Error {}

export class MobileReauthorizationRequiredError extends Error {
	readonly folderName: string
	readonly vaultPath: string

	constructor(vaultPath: string, folderName: string, options?: ErrorOptions) {
		super(`Pitaya needs access to “${folderName}” again.`, options)
		this.folderName = folderName
		this.vaultPath = vaultPath
	}
}

export class FolderNotOnDeviceError extends Error {
	constructor(folderName: string) {
		super(
			`“${folderName}” is not stored on this device. Pitaya cannot open folders of Google Drive ` +
				"and other apps. Choose a folder on the device or on its memory card.",
		)
	}
}

export function isNotFoundError(error: unknown): boolean {
	return (
		error instanceof MobilePathNotFoundError ||
		(error instanceof CoreProblem && error.kind === "missing")
	)
}

export function isReauthorizationRequiredError(
	error: unknown,
): error is MobileReauthorizationRequiredError {
	return error instanceof MobileReauthorizationRequiredError
}
