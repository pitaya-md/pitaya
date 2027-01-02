import { describe, expect, it } from "vitest"

import { createAccessEvaluator } from "@/sync/access"

const NFC = "coleção/ação.md"
const NFD = NFC.normalize("NFD")

describe("text that names a note in decomposed Unicode", () => {
	it("applies access rules", () => {
		const access = createAccessEvaluator({
			all: false,
			base: "edit",
			rules: [{ path: "coleção/".normalize("NFD"), level: "none" }],
		})

		expect(access.canRead(NFC)).toBe(false)
		expect(access.canRead(NFD)).toBe(false)
	})
})
