import { Alert, AppState, PermissionsAndroid, Platform } from "react-native"

import { PitayaNative } from "../../modules/pitaya-native"

const fileScheme = "file://"
const firstAndroidWithSettings = 30

export function toFileUri(path: string): string {
	return `${fileScheme}${path.split("/").map(encodeURIComponent).join("/")}`
}

/** What Android gives for a folder that a provider serves, when the folder is on this device. */
export function toDiskUri(uri: string): string | null {
	if (uri.startsWith(fileScheme)) return uri
	const path = PitayaNative?.folderPath?.(uri)
	return path ? toFileUri(path) : null
}

/** iOS gives access to each folder as the person picks it. */
export function hasFolderAccess(): boolean {
	return PitayaNative?.hasFolderAccess?.() ?? true
}

function confirmAccess(): Promise<boolean> {
	return new Promise((resolve) => {
		Alert.alert(
			"Allow access to your files",
			"To open a folder outside the app, Pitaya needs the Android permission to manage all files. " +
				"It only reads and changes the folders that you open.",
			[
				{ onPress: () => resolve(false), style: "cancel", text: "Not now" },
				{ onPress: () => resolve(true), text: "Continue" },
			],
			{ cancelable: true, onDismiss: () => resolve(false) },
		)
	})
}

function untilReturn(): Promise<void> {
	return new Promise((resolve) => {
		let left = false
		const subscription = AppState.addEventListener("change", (state) => {
			if (state !== "active") {
				left = true
			} else if (left) {
				subscription.remove()
				resolve()
			}
		})
	})
}

async function requestAccess(): Promise<void> {
	if (Number(Platform.Version) < firstAndroidWithSettings) {
		await PermissionsAndroid.request(PermissionsAndroid.PERMISSIONS.WRITE_EXTERNAL_STORAGE)
		return
	}
	const returned = untilReturn()
	await PitayaNative?.openFolderAccessSettings?.()
	await returned
}

/** Asks for the access to folders outside the app, unless it is there. */
export async function askFolderAccess(): Promise<boolean> {
	if (hasFolderAccess()) return true
	if (!(await confirmAccess())) return false
	await requestAccess()
	if (hasFolderAccess()) return true
	Alert.alert(
		"Access was not given",
		"Folders outside the app stay closed. Vaults that Pitaya keeps in the app work as before.",
	)
	return false
}
