import type { FoundNote, PitayaCoreModule } from "../../modules/pitaya-core"
import { askVault, toCorePath } from "./coreVaults"

export type { FoundNote, Passage } from "../../modules/pitaya-core"

type Search = (core: PitayaCoreModule, vault: string) => Promise<FoundNote[]>

async function ask(vaultPath: string, search: Search): Promise<FoundNote[]> {
	return askVault(await toCorePath(vaultPath), search)
}

export function searchNotes(vaultPath: string, query: string, limit: number) {
	return ask(vaultPath, (core, vault) => core.searchNotes(vault, query, limit))
}

export function searchNoteNames(vaultPath: string, query: string, limit: number) {
	return ask(vaultPath, (core, vault) => core.searchNoteNames(vault, query, limit))
}

/** `notePath` and `linked` are relative to the vault, like the paths of the notes found. */
export function findUnlinkedMentions(
	vaultPath: string,
	notePath: string,
	linked: string[],
	limit: number,
) {
	return ask(vaultPath, (core, vault) => core.unlinkedMentions(vault, notePath, linked, limit))
}
