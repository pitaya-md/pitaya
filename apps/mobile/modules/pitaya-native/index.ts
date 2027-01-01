import { requireOptionalNativeModule } from "expo"

export interface ResolvedBookmark {
	uri: string
	stale: boolean
}

/** `taken` also opens the keyboard. `blocked` keeps the focus and the keyboard away. */
export type WebViewFocus = "allowed" | "blocked" | "taken"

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
	/** Android only. `nativeId` names a view with a web view in it. */
	setWebViewFocus?(nativeId: string, focus: WebViewFocus): Promise<void>
	extractPdfText(uri: string): Promise<string[]>
}

export const PitayaNative = requireOptionalNativeModule<PitayaNativeModule>("PitayaNative")
