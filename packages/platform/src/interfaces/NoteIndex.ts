/** A tag in lower case and without `#`. `work/project` also gives `work`. */
export interface VaultTag {
	tag: string
	/** How many notes have exactly this tag. */
	notes: number
	/** How many have this tag or one below it. */
	notesWithin: number
}

export interface TaggedNote {
	path: string
	tags: string[]
}

/** Another note with links to a note. `passage` is the line of the first one. */
export interface Backlink {
	path: string
	title: string
	passage: string
}

/** Dates are `2026-10-05` and times are `09:30`. */
export interface NoteTask {
	path: string
	/** Counts from zero, from the start of the file. */
	line: number
	/** The whole line. */
	source: string
	title: string
	isDone: boolean
	due: string | null
	time: string | null
	/** Without a date it is on the due date. */
	reminder: { date: string | null; time: string } | null
	repeat: {
		unit: "day" | "week" | "month" | "year"
		interval: number
		dayOfMonth: number | null
		whenDone: boolean
	} | null
	done: string | null
}

/** How many notes have a property, and how many have each of its texts. */
export interface PropertyUse {
	notes: number
	values: Record<string, number>
}

/** What the notes of a vault have, as they are on the disk when asked. Paths are absolute. */
export interface NoteIndex {
	/** Each tag before those below it, the most used first. */
	tags(vaultPath: string): Promise<VaultTag[]>
	/** The notes with this tag or one below it. */
	taggedNotes(vaultPath: string, tag: string): Promise<TaggedNote[]>
	backlinks(vaultPath: string, notePath: string): Promise<Backlink[]>
	/** Every task with a title, those of the inbox of the vault first. */
	tasks(vaultPath: string): Promise<NoteTask[]>
	/** One for each key, in the same order. */
	propertyUses(vaultPath: string, keys: string[]): Promise<PropertyUse[]>
}
