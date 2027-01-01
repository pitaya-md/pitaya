import { describe, expect, it } from "vitest"

import {
	asksScheme,
	folderQuestion,
	stepAfterName,
	stepWhenReady,
} from "@/features/onboarding/flowRules"

describe("onboarding steps", () => {
	it("asks for a look only on the first vault, and not when Obsidian brings one", () => {
		expect(asksScheme(true, false)).toBe(true)
		expect(asksScheme(true, true)).toBe(false)
		expect(asksScheme(false, false)).toBe(false)
	})

	it("keeps the first vault on this phone when there is no account", () => {
		expect(stepAfterName(true, false)).toBe("scheme")
		expect(stepAfterName(true, true)).toBe("sync")
		expect(stepAfterName(false, false)).toBe("sync")
	})

	it("asks for the look before the vault opens", () => {
		expect(
			stepWhenReady({
				isFirst: true,
				signedIn: false,
				usesObsidianSettings: false,
				wantsSync: false,
			}),
		).toBe("scheme")
		expect(
			stepWhenReady({
				isFirst: true,
				signedIn: true,
				usesObsidianSettings: true,
				wantsSync: true,
			}),
		).toBe("remote")
		expect(
			stepWhenReady({
				isFirst: false,
				signedIn: false,
				usesObsidianSettings: false,
				wantsSync: false,
			}),
		).toBe("open")
	})

	it("names the folder question from what is in it", () => {
		expect(folderQuestion("Notes", true).title).toBe("Open Notes")
		expect(folderQuestion("Notes", false).title).toBe("What should show in Notes?")
	})
})
