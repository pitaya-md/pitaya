import { requireOptionalNativeModule } from "expo"

export interface ResolvedBookmark {
	uri: string
	stale: boolean
}

interface PitayaNativeModule {
	createBookmark(uri: string): string | null
	resolveBookmark(bookmark: string): ResolvedBookmark | null
	/**
	 * Android only. Where a folder that the person picked is on the disk, or `null` when it is not on
	 * the device.
	 */
	folderPath?(uri: string): string | null
	/** Android only. Whether the app may open folders outside its own. */
	hasFolderAccess?(): boolean
	/** Android 11 and later. */
	openFolderAccessSettings?(): Promise<void>
	/** Android only. */
	setNavigationBarDark?(dark: boolean): Promise<void>
<<<<<<< HEAD
	/** Android only. Nothing inside the view that `nativeId` names takes the focus or the keyboard. */
	keepFocusOut?(nativeId: string): Promise<void>
	/** Android only. What other apps shared and no note has yet, as JSON. */
	sharedItems?(): Promise<string>
	/** Android only. Deletes the item with its files. */
	forgetSharedItem?(id: string): Promise<void>
	/** Android only. Shows `message` and goes back to the app that the person came from. */
	leaveToOtherApp?(message: string): Promise<void>
=======
>>>>>>> origin/main
	extractPdfText(uri: string): Promise<string[]>
}

export const PitayaNative = requireOptionalNativeModule<PitayaNativeModule>("PitayaNative")
