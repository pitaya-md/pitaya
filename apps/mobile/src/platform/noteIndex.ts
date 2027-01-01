import type { NoteIndex } from "@pitaya/platform"
import { joinPath } from "@pitaya/platform/utils"

import type { LinkEnd, NoteSuggestion, PitayaCoreModule } from "../../modules/pitaya-core"
import type { TypedStart } from "../../modules/pitaya-core/noteField"
import { askVault, toCorePath } from "./coreVaults"

async function ask<T>(
	vaultPath: string,
	question: (core: PitayaCoreModule, vault: string) => Promise<T>,
): Promise<T> {
	return askVault(await toCorePath(vaultPath), question)
}

function withWholePaths<T extends { path: string }>(vaultPath: string, found: T[]): T[] {
	return found.map((item) => ({ ...item, path: joinPath(vaultPath, item.path) }))
}

export const noteIndexApi: NoteIndex = {
	tags: (vaultPath) => ask(vaultPath, (core, vault) => core.vaultTags(vault)),

	tagColors: (vaultPath) => ask(vaultPath, (core, vault) => core.tagColors(vault)),

	changeTagColors: (vaultPath, cleared, chosen) =>
		ask(vaultPath, (core, vault) => core.changeTagColors(vault, cleared, chosen)),

	taggedNotes: async (vaultPath, tag) =>
		withWholePaths(vaultPath, await ask(vaultPath, (core, vault) => core.taggedNotes(vault, tag))),

	backlinks: async (vaultPath, notePath) => {
		const note = await toCorePath(notePath)
		const found = await askVault(note, (core, vault) => core.backlinks(vault, note.path))
		return withWholePaths(vaultPath, found)
	},

	propertyUses: (vaultPath, keys) =>
		ask(vaultPath, (core, vault) => core.propertyUses(vault, keys)),
}

/** Where the system finds a picture that a note shows. */
export async function findPicture(notePath: string, destination: string): Promise<string | null> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.findPicture(vault, note.path, destination))
}

/** What finishes the text that a person types in a note, the best first. */
export async function suggestInNote(
	notePath: string,
	{ kind, query }: TypedStart,
): Promise<NoteSuggestion[]> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.suggest(vault, note.path, kind, query))
}

/** The file that a link in a note leads to. */
export async function findLinkEnd(
	notePath: string,
	target: string,
	isWiki: boolean,
): Promise<LinkEnd> {
	const note = await toCorePath(notePath)
	const end = await askVault(note, (core, vault) =>
		core.followLink(vault, note.path, target, isWiki),
	)
	return { ...end, path: end.path === null ? null : joinPath(note.root.logicalPath, end.path) }
}
