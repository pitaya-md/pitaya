import { requireOptionalNativeModule } from "expo"

export interface ResolvedBookmark {
	uri: string
	stale: boolean
}

interface PitayaNativeModule {
	createBookmark(uri: string): string | null
	resolveBookmark(bookmark: string): ResolvedBookmark | null
	takePersistablePermission(uri: string): boolean
	/** Android only. */
	setNavigationBarDark?(dark: boolean): Promise<void>
	/** Android only. */
	focusWebView?(): Promise<void>
	extractPdfText(uri: string): Promise<string[]>
	aes256GcmSeal(key: Uint8Array, nonce: Uint8Array, plaintext: Uint8Array): Uint8Array
	aes256GcmOpen(
		key: Uint8Array,
		nonce: Uint8Array,
		ciphertext: Uint8Array,
		tag: Uint8Array,
	): Uint8Array
}

export const PitayaNative = requireOptionalNativeModule<PitayaNativeModule>("PitayaNative")
