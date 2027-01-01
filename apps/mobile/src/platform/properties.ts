import type { NoteStamps, NoteSyncMetadata } from "@pitaya/platform"

import { askVault, toCorePath } from "./coreVaults"
import { currentAuthor, describeReader } from "./reader"

/** An option, a tag or a person. */
export interface PropertyChoice {
	id: string
	label: string
	/** One of the palette, such as `blue`, or `#rrggbb`. */
	color: string
}

export type PropertyBase =
	| "text"
	| "number"
	| "select"
	| "tags"
	| "person"
	| "date"
	| "checkbox"
	| "url"
	| "email"
	| "phone"

/** A property with its value in one note. */
export interface NoteProperty {
	key: string
	name: string
	kind: string
	kindName: string
	/** The type whose controls show it. */
	base: PropertyBase
	holdsMany: boolean
	hidesEmpty: boolean
	/** In the order of the menus. */
	options: PropertyChoice[]
	/** Whether the note has the key, also without a value. */
	isOnNote: boolean
	/** One for each option, tag or person. */
	values: PropertyChoice[]
	/** Empty without a value. */
	text: string
	/** What a field for text starts with. */
	draft: string
	/** What a tap on the value opens. */
	link: string | null
	isChecked: boolean
	/** Such as `2026-10-05`. */
	day: string | null
}

export interface NoteProperties {
	/** What the block of the note shows, in this order. */
	shown: NoteProperty[]
	/** What only the app writes. */
	automatic: NoteProperty[]
	others: NoteProperty[]
}

/** A property of the database around a note. Goes back to the core as it came. */
export type SharedProperty = { key: string; kind: string }

export type PropertyEdit =
	/** Nothing takes the property away. */
	| { set: string | string[] | boolean | null }
	/** Selects an option, a tag or a person, or takes it out. */
	| { choose: string }
	| { draft: string }

/** A change in the whole vault. */
export type DefinitionChange =
	| { rename: string }
	| { kind: string }
	| { holdsMany: boolean }
	| { hidesEmpty: boolean }
	| { addOption: string }
	| { renameOption: { option: string; name: string } }
	| { colorOption: { option: string; color: string } }
	| { removeOption: string }

/** What the text of a note does not say about its properties. */
export interface PropertyContext {
	shared: SharedProperty[]
	/** The keys that a person asked to see without a value. */
	revealed: string[]
	origin: NoteSyncMetadata | null
}

/** None outside of a database. */
export async function readSharedProperties(notePath: string): Promise<SharedProperty[]> {
	const note = await toCorePath(notePath)
	return JSON.parse(await askVault(note, (core, vault) => core.sharedProperties(vault, note.path)))
}

export async function readNoteProperties(
	notePath: string,
	text: string,
	context: PropertyContext,
): Promise<NoteProperties> {
	const [note, reader] = await Promise.all([toCorePath(notePath), describeReader()])
	const all = JSON.stringify({ ...context, reader })
	return JSON.parse(
		await askVault(note, (core, vault) => core.noteProperties(vault, note.path, text, all)),
	)
}

/** Returns the text of the note after the edit. */
export async function editProperty(
	notePath: string,
	text: string,
	key: string,
	edit: PropertyEdit,
): Promise<string> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.editProperty(vault, text, key, JSON.stringify(edit)))
}

/** Returns the key. */
export async function defineProperty(
	vaultPath: string,
	name: string,
	kind: string,
): Promise<string> {
	const vault = await toCorePath(vaultPath)
	return askVault(vault, (core, location) => core.defineProperty(location, name, kind))
}

/** What the vault knows already stays. Returns how many are new. */
export async function importProperties(
	vaultPath: string,
	properties: { key: string; type: string }[],
): Promise<number> {
	const vault = await toCorePath(vaultPath)
	return askVault(vault, (core, location) =>
		core.importProperties(location, JSON.stringify(properties)),
	)
}

/** One that only notes have gets a definition first. Returns the id of a new option. */
export async function changeProperty(
	vaultPath: string,
	{ key, kind }: Pick<NoteProperty, "key" | "kind">,
	change: DefinitionChange,
): Promise<string | null> {
	const vault = await toCorePath(vaultPath)
	return askVault(vault, (core, location) =>
		core.changeProperty(location, key, kind, JSON.stringify(change)),
	)
}

export const noteStampsApi: NoteStamps = {
	stamp: async (path, text, write) => {
		const [note, author] = await Promise.all([toCorePath(path), currentAuthor()])
		return askVault(note, (core, vault) => core.stampNote(vault, text, write, author))
	},
}
