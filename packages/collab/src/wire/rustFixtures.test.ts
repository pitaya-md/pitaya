import { afterEach, describe, expect, it, vi } from "vitest"
import { deriveCollabKey, openCollabPayload, sealCollabPayload } from "./crypto"
import {
	COLLAB_OPS,
	decodeServerFrame,
	encodeBase64,
	encodeClientFrame,
	encodeCompactMessage,
	parseControlMessage,
} from "./frames"

const FIXTURES = "../../../../fixtures/sync"

const vaultKey = Uint8Array.from({ length: 32 }, (_, index) => index * 7 + 1)
const nonce = Uint8Array.from({ length: 12 }, (_, index) => 200 - index)
const vaultId = "0f8b1c52-3f0e-4d59-9a53-5f1f5f3c2a10"

const decodeBase64 = (text: string) =>
	Uint8Array.from(atob(text), (character) => character.charCodeAt(0))

afterEach(() => vi.restoreAllMocks())

describe("collab fixtures", () => {
	it("produces the envelopes and frames the Rust client reads", async () => {
		vi.spyOn(globalThis.crypto, "getRandomValues").mockImplementation((target) => {
			;(target as unknown as Uint8Array).set(nonce)
			return target
		})
		const key = deriveCollabKey(vaultKey)
		const envelopes = ["", "yjs update", "ção 🔋".repeat(100)].map((text) => {
			const payload = new TextEncoder().encode(text)
			return {
				payload: encodeBase64(payload),
				envelope: encodeBase64(sealCollabPayload(key, vaultId, payload)),
			}
		})
		const payload = Uint8Array.of(9, 8, 7)
		const serverFrames = [
			Uint8Array.of(3, 0, 1, 2),
			Uint8Array.of(4, 2, 97, 98, 5),
			Uint8Array.of(1, 0),
			Uint8Array.of(5, 0, 1),
			Uint8Array.of(3, 4, 97),
			Uint8Array.of(3),
			new Uint8Array(),
		].map((bytes) => {
			const frame = decodeServerFrame(bytes)
			return {
				bytes: encodeBase64(bytes),
				frame: frame && { ...frame, payload: encodeBase64(frame.payload) },
			}
		})
		const peer = {
			client_id: "client-1",
			user_id: "user-1",
			display_name: "Ana",
			avatar_url: "",
			can_write: true,
		}
		const messages = [
			{ type: "welcome", client_id: "client-1", up_to: 12, from: peer, peers: [peer] },
			{ type: "welcome", from: peer, peers: null },
			{ type: "synced" },
			{ type: "ping" },
			{ type: "peer_joined", peer },
			{ type: "peer_left", client_id: "client-1" },
			{ type: "future" },
		].map((message) => ({ message, parsed: parseControlMessage(JSON.stringify(message)) }))

		await expect(
			`${JSON.stringify(
				{
					vaultKey: encodeBase64(vaultKey),
					vaultId,
					nonce: encodeBase64(nonce),
					envelopes,
					clientFrames: Object.values(COLLAB_OPS).map((op) =>
						encodeBase64(encodeClientFrame(op, payload)),
					),
					serverFrames,
					messages,
					compact: encodeCompactMessage(payload, 42),
				},
				null,
				"\t",
			)}\n`,
		).toMatchFileSnapshot(`${FIXTURES}/typescript/collab.json`)
	})

	it("opens envelopes sealed by the Rust client", async () => {
		const { default: rust } = (await import(
			/* @vite-ignore */ new URL(`${FIXTURES}/rust.json`, import.meta.url).href
		)) as { default: Record<string, string> }
		const key = deriveCollabKey(decodeBase64(rust.vaultKey ?? ""))
		const envelope = decodeBase64(rust.collabEnvelope ?? "")
		const id = rust.vaultId ?? ""

		expect(encodeBase64(openCollabPayload(key, id, envelope))).toBe(rust.collabPayload)
		expect(() => openCollabPayload(key, `${id}x`, envelope)).toThrow()
		expect(() => openCollabPayload(deriveCollabKey(vaultKey), id, envelope)).toThrow()
		for (let index = 0; index < envelope.length; index += 1) {
			const tampered = Uint8Array.from(envelope)
			tampered[index] = (tampered[index] ?? 0) ^ 1
			expect(() => openCollabPayload(key, id, tampered)).toThrow()
			expect(() => openCollabPayload(key, id, envelope.subarray(0, index))).toThrow()
		}
	})
})
