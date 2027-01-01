import type { StepScheme } from "@/components/ui/stepScreenTypes"

export type FlowStep = "sync" | "scheme" | "open" | "remote" | "folder" | "name"

export interface FolderQuestion {
	message: string
	title: string
}

/** The first vault asks for a look, unless Obsidian already brings one. */
export function asksScheme(isFirst: boolean, usesObsidianSettings: boolean): boolean {
	return isFirst && !usesObsidianSettings
}

/** After the name of a new vault. The first vault without an account stays on this phone. */
export function stepAfterName(isFirst: boolean, signedIn: boolean): FlowStep {
	if (isFirst && !signedIn) return asksScheme(true, false) ? "scheme" : "open"
	return "sync"
}

/** After the folder, the sync choice, or the look. The vault opens only at the end. */
export function stepWhenReady(input: {
	isFirst: boolean
	signedIn: boolean
	usesObsidianSettings: boolean
	wantsSync: boolean
}): FlowStep {
	if (asksScheme(input.isFirst, input.usesObsidianSettings)) return "scheme"
	if (input.wantsSync) return input.signedIn ? "remote" : "sync"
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
