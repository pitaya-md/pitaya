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

/** How many notes have a property, and how many have each of its texts. */
export interface PropertyUse {
	notes: number
	values: Record<string, number>
}

/** What the notes of a vault have, as they are on the disk when asked. Paths are absolute. */
export interface NoteIndex {
	/** Each tag before those below it, the most used first. */
	tags(vaultPath: string): Promise<VaultTag[]>
	/** The color of each tag. Everyone in the vault shares them. */
	tagColors(vaultPath: string): Promise<Record<string, string>>
	/** Returns all colors after the change. */
	changeTagColors(
		vaultPath: string,
		cleared: string[],
		chosen: Record<string, string>,
	): Promise<Record<string, string>>
	/** The notes with this tag or one below it. */
	taggedNotes(vaultPath: string, tag: string): Promise<TaggedNote[]>
	backlinks(vaultPath: string, notePath: string): Promise<Backlink[]>
	/** One for each key, in the same order. */
	propertyUses(vaultPath: string, keys: string[]): Promise<PropertyUse[]>
}
