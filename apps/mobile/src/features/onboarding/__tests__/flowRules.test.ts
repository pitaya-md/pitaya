import { describe, expect, it } from "vitest"

import {
	asksScheme,
	asksSyncChoice,
	folderQuestion,
	stepAfterQuestions,
} from "@/features/onboarding/flowRules"

describe("onboarding steps", () => {
	it("asks for a look only on the first vault, and not when Obsidian brings one", () => {
		expect(asksScheme(true, false)).toBe(true)
		expect(asksScheme(true, true)).toBe(false)
		expect(asksScheme(false, false)).toBe(false)
	})

	it("puts the sync choice on create and folder, except the first vault with no account", () => {
		expect(asksSyncChoice(true, false)).toBe(false)
		expect(asksSyncChoice(true, true)).toBe(true)
		expect(asksSyncChoice(false, false)).toBe(true)
	})

	it("asks for the look, then the protection, before the vault opens", () => {
		expect(
			stepAfterQuestions({
				isFirst: true,
				signedIn: false,
				usesObsidianSettings: false,
				wantsSync: false,
			}),
		).toBe("scheme")
		expect(
			stepAfterQuestions({
				isFirst: true,
				signedIn: true,
				usesObsidianSettings: true,
				wantsSync: true,
			}),
		).toBe("protection")
		expect(
			stepAfterQuestions({
				isFirst: false,
				signedIn: false,
				usesObsidianSettings: false,
				wantsSync: false,
			}),
		).toBe("open")
		expect(
			stepAfterQuestions({
				isFirst: false,
				signedIn: true,
				usesObsidianSettings: false,
				wantsSync: true,
			}),
		).toBe("protection")
	})

	it("names the folder question from what is in it", () => {
		expect(folderQuestion("Notes", true).message).toContain("no notes")
		expect(folderQuestion("Notes", false).message).toBe("The files stay where they are.")
	})
})
