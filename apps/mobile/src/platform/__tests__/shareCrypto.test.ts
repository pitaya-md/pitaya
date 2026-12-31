import { expect, it, vi } from "vitest"
import fixture from "../../../../../fixtures/sync/rust.json"
import { fromBase64 } from "../base64"
import { shareCrypto } from "../shareCrypto"

vi.mock("expo-crypto", () => ({
	getRandomValues: (bytes: Uint8Array<ArrayBuffer>) => crypto.getRandomValues(bytes),
}))
vi.mock("../../../modules/pitaya-native", () => ({ PitayaNative: null }))

it("opens what the Rust code sealed, and its own links", async () => {
	const vaultKey = shareCrypto.decodeVek(fixture.vaultKey)
	expect(shareCrypto.unwrapShareKey(fixture.sealedNote, vaultKey)).toEqual(fromBase64(fixture.note))
	expect(shareCrypto.encodeShareKey(shareCrypto.decodeShareKey(fixture.linkKey))).toBe(
		fixture.linkKey,
	)

	const { key, wrappedKey } = shareCrypto.createShareKey(vaultKey)
	const note = new TextEncoder().encode("a shared note")
	const sealed = await shareCrypto.sealShareBundle(
		note,
		shareCrypto.unwrapShareKey(wrappedKey, vaultKey),
	)
	expect(await shareCrypto.openShareBundle(sealed, key)).toEqual(note)
})
