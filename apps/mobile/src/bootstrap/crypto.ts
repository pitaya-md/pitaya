import * as ExpoCrypto from "expo-crypto"

/** Hermes has no `crypto`, and shared code makes ids and the nonces of live editing with it. */
export function installMobileCrypto(): void {
	const provided = {
		getRandomValues: ExpoCrypto.getRandomValues,
		randomUUID: ExpoCrypto.randomUUID,
	}
	const existing: Partial<Crypto> | undefined = globalThis.crypto
	if (!existing) {
		Object.defineProperty(globalThis, "crypto", { configurable: true, value: provided })
		return
	}
	for (const [name, value] of Object.entries(provided)) {
		if (name in existing) continue
		Object.defineProperty(existing, name, { configurable: true, value })
	}
}
