import { askVault, toCorePath } from "./coreVaults"

/** `text` is that of the note, which the disk may not have yet. */
export async function exportNoteText(
	notePath: string,
	text: string,
	format: "html" | "csv",
): Promise<string> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) =>
		format === "csv"
			? core.exportCsv(vault, note.path, text)
			: core.exportHtml(vault, note.path, text),
	)
}
