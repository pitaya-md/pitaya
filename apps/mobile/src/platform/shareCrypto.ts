import { gcm } from "@noble/ciphers/aes.js"
import type { ShareCrypto } from "@pitaya/sync-api"
import * as ExpoCrypto from "expo-crypto"
import { gunzipSync, gzipSync } from "fflate"

import { PitayaNative } from "../../modules/pitaya-native"
import { fromBase64, toBase64 } from "./base64"

const KEY_LENGTH = 32
const NONCE_LENGTH = 12
const TAG_LENGTH = 16

function checkKey(key: Uint8Array, name: string): Uint8Array {
	if (key.length !== KEY_LENGTH) throw new Error(`Invalid ${name}`)
	return key
}

export function decodeVaultKey(encoded: string): Uint8Array {
	return checkKey(fromBase64(encoded), "vault key")
}

/** Returns the nonce, the ciphertext and the tag, one after the other. */
function seal(plaintext: Uint8Array, key: Uint8Array): Uint8Array {
	const nonce = ExpoCrypto.getRandomValues(new Uint8Array(NONCE_LENGTH))
	const ciphertext = PitayaNative
		? PitayaNative.aes256GcmSeal(key, nonce, plaintext)
		: gcm(key, nonce).encrypt(plaintext)
	const sealed = new Uint8Array(NONCE_LENGTH + ciphertext.length)
	sealed.set(nonce)
	sealed.set(ciphertext, NONCE_LENGTH)
	return sealed
}

function open(sealed: Uint8Array, key: Uint8Array): Uint8Array {
	if (sealed.length < NONCE_LENGTH + TAG_LENGTH) throw new Error("Ciphertext too short")
	const nonce = sealed.subarray(0, NONCE_LENGTH)
	const tagStart = sealed.length - TAG_LENGTH
	return PitayaNative
		? PitayaNative.aes256GcmOpen(
				key,
				nonce,
				sealed.subarray(NONCE_LENGTH, tagStart),
				sealed.subarray(tagStart),
			)
		: gcm(key, nonce).decrypt(sealed.subarray(NONCE_LENGTH))
}

export const shareCrypto: ShareCrypto = {
	decodeVek: decodeVaultKey,
	createShareKey: (vaultKey) => {
		const key = ExpoCrypto.getRandomValues(new Uint8Array(KEY_LENGTH))
		return { key, wrappedKey: toBase64(seal(key, vaultKey)) }
	},
	unwrapShareKey: (wrappedKey, vaultKey) => open(fromBase64(wrappedKey), vaultKey),
	encodeShareKey: (key) =>
		toBase64(key).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/u, ""),
	decodeShareKey: (encoded) =>
		checkKey(
			fromBase64(encoded.replaceAll("-", "+").replaceAll("_", "/")),
			"key in the link of the note",
		),
	sealShareBundle: async (plaintext, key) => seal(gzipSync(plaintext), key),
	openShareBundle: async (sealed, key) => gunzipSync(open(sealed, key)),
}
