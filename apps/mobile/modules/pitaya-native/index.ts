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
	hkdfSha256(ikm: Uint8Array, salt: Uint8Array, info: string, length: number): Uint8Array
	x25519PublicKey(privateKey: Uint8Array): Uint8Array
	x25519SharedSecret(privateKey: Uint8Array, publicKey: Uint8Array): Uint8Array
	sha256(data: Uint8Array): Uint8Array
}

export const PitayaNative = requireOptionalNativeModule<PitayaNativeModule>("PitayaNative")
