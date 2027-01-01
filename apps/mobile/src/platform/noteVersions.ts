import type { ChangeReason, KeptVersion } from "../../modules/pitaya-core"
import { askCore } from "./core"
import { askVault, toCorePath } from "./coreVaults"

export type { KeptVersion }

/** A line that two texts share or not, or how many lines without a change are left out. */
export type TextChange =
	| { type: "gap"; count: number }
	| {
			type: "line"
			kind: "same" | "add" | "del"
			segments: { text: string; changed: boolean }[]
	  }

export interface ChangedWords {
	added: number
	removed: number
}

export async function readNoteVersions(notePath: string): Promise<KeptVersion[]> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.noteVersions(vault, note.path))
}

export async function readNoteVersion(notePath: string, id: string): Promise<string> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.readNoteVersion(vault, note.path, id))
}

export async function keepNoteVersion(
	notePath: string,
	text: string,
	reason: ChangeReason,
): Promise<void> {
	const note = await toCorePath(notePath)
	await askVault(note, (core, vault) => core.keepNoteVersion(vault, note.path, text, reason))
}

export async function compareTexts(before: string, after: string): Promise<TextChange[]> {
	return JSON.parse(await askCore((core) => core.textChanges(before, after)))
}

export async function countChangedWords(before: string, after: string): Promise<ChangedWords> {
	return JSON.parse(await askCore((core) => core.changedWords(before, after)))
}
