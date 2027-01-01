/** Why the app writes a note. */
export type NoteWrite = "created" | "duplicated" | "saved"

/** What the app itself writes in a note, such as when it was made and who edited it last. */
export interface NoteStamps {
	/** Returns the text to write. `path` is the note, or a folder of its vault. */
	stamp(path: string, text: string, write: NoteWrite): Promise<string>
}
