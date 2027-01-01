import type { StepScheme } from "@/components/ui/stepScreenTypes"

export type FlowStep = "scheme" | "protection" | "open"

export interface FolderQuestion {
	message: string
	title: string
}

/** The first vault asks for a look, unless Obsidian already brings one. */
export function asksScheme(isFirst: boolean, usesObsidianSettings: boolean): boolean {
	return isFirst && !usesObsidianSettings
}

/** Desktop puts the sync choice on create and folder, except the first vault with no account. */
export function asksSyncChoice(isFirst: boolean, signedIn: boolean): boolean {
	return signedIn || !isFirst
}

export function syncChoiceLabel(signedIn: boolean): string {
	return signedIn ? "Sync with my account" : "Set up sync next"
}

/** After the name, the folder, or the look. The vault opens only at the end. */
export function stepAfterQuestions(input: {
	isFirst: boolean
	signedIn: boolean
	usesObsidianSettings: boolean
	wantsSync: boolean
}): FlowStep {
	if (asksScheme(input.isFirst, input.usesObsidianSettings)) return "scheme"
	if (input.wantsSync && input.signedIn) return "protection"
	return "open"
}

export function folderQuestion(name: string, isEmpty: boolean): FolderQuestion {
	if (isEmpty) {
		return {
			message:
				"There are no notes in it yet. Pitaya adds a small hidden folder for its settings.",
			title: `Open ${name}`,
		}
	}
	return {
		message: "The files stay where they are. This is only what the app shows.",
		title: `What should show in ${name}?`,
	}
}

export function schemeLabel(scheme: StepScheme): string {
	if (scheme === "light") return "Light"
	if (scheme === "dark") return "Dark"
	return "System"
}
