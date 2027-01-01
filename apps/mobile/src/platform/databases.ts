import { getPropertiesRuntime, type PropertyColor, type PropertyDefinition } from "@pitaya/properties"
import { joinPath, toVaultRelativePath } from "@pitaya/platform/utils"

import { askCoreNow } from "./core"
import { askVault, toCorePath } from "./coreVaults"
import { toLocalDate } from "./tasks"

export interface DatabaseFolder {
	folderPath: string
	/** The note that has the views. */
	notePath: string
}

/** A folder that can become a database. */
export interface PlainFolder {
	/** Relative to the vault. */
	label: string
	folderPath: string
	notes: number
	/** How many different properties its notes have. */
	properties: number
}

export type DatabaseViewKind = "table" | "board" | "calendar" | "gallery"

export interface DatabaseViewName {
	id: string
	name: string
	kind: DatabaseViewKind
}

export interface DatabaseProperty {
	key: string
	name: string
}

export interface DatabaseSort {
	key: string
	isDescending: boolean
}

export interface DatabaseFilter {
	label: string
	isOn: boolean
	/** Goes back to the core as it came. */
	filter: unknown
}

export interface DatabaseOption {
	id: string
	label: string
	color: PropertyColor
}

export interface DatabaseColumn extends DatabaseProperty {
	kind: string
}

export interface DatabaseDue {
	label: string
	tone: "late" | "soon" | "plain"
}

export type DatabaseCell =
	| "empty"
	| { option: DatabaseOption }
	| { person: string }
	| { due: DatabaseDue }
	| { tags: string }
	| { text: string }

export interface DatabaseRow {
	path: string
	title: string
	excerpt: string
	/** One for each column. */
	cells: DatabaseCell[]
	status: DatabaseOption | null
	owner: string | null
	due: DatabaseDue | null
}

export interface DatabaseGroup {
	id: string
	label: string
	option: DatabaseOption | null
	person: string | null
	/** Places in the rows of the page, as all lists of rows here. */
	rows: number[]
}

export interface DatabaseRowTemplate {
	id: string
	name: string
	headings: string
}

/** A database as one of its views shows it. */
export interface DatabasePage {
	views: DatabaseViewName[]
	view: DatabaseViewName
	sort: DatabaseSort | null
	sortChoices: { label: string; sort: DatabaseSort }[]
	group: string | null
	groupChoices: DatabaseProperty[]
	filters: DatabaseFilter[]
	properties: DatabaseProperty[]
	columns: DatabaseColumn[]
	status: { key: string; holdsMany: boolean; choices: DatabaseOption[] } | null
	groups: DatabaseGroup[]
	rows: DatabaseRow[]
	/** Only a calendar has days. */
	days: { day: string; rows: number[] }[]
	undated: number[]
	templates: DatabaseRowTemplate[]
}

export type DatabaseChange =
	/** Makes the note a database, if it is not one. */
	| "start"
	| { addView: { kind: DatabaseViewKind; from: string } }
	| { duplicateView: { view: string } }
	| { renameView: { view: string; name: string } }
	| { removeView: { view: string } }
	| { sort: { view: string; sort: DatabaseSort | null } }
	| { group: { view: string; key: string | null } }
	| { filter: { view: string; filter: unknown; isOn: boolean } }
	| { columns: { view: string; keys: string[] } }
	| { addTemplate: { name: string; text: string } }
	| { renameRow: { from: string; to: string } }

export interface DatabasePreset {
	id: string
	name: string
	hint: string
	sampleCount: number
	propertyCount: number
	/** The preset itself, as people share it. */
	text: string
}

async function describeReader(vaultPath: string): Promise<string> {
	const author = await getPropertiesRuntime().identity.getAuthorContext(vaultPath)
	const { locale, timeZone } = Intl.DateTimeFormat().resolvedOptions()
	return JSON.stringify({
		device: author.currentDeviceId,
		devices: author.devices,
		locale,
		members: author.members,
		timeZone,
		today: toLocalDate(new Date()),
		user: author.currentUserId,
	})
}

/** A path inside the vault, as the core wants it. */
async function inVault(vaultPath: string, path: string) {
	const relative = toVaultRelativePath(path, vaultPath)
	if (relative === null) throw new Error(`${path} is not inside ${vaultPath}`)
	return { relative, vault: await toCorePath(vaultPath) }
}

export async function readDatabases(vaultPath: string): Promise<DatabaseFolder[]> {
	const vault = await toCorePath(vaultPath)
	const databases: { folder: string; note: string }[] = JSON.parse(
		await askVault(vault, (core, location) => core.databases(location)),
	)
	return databases.map(({ folder, note }) => ({
		folderPath: joinPath(vaultPath, folder),
		notePath: joinPath(vaultPath, note),
	}))
}

/** The folders without views, those with more notes first. */
export async function readPlainFolders(vaultPath: string, most: number): Promise<PlainFolder[]> {
	const vault = await toCorePath(vaultPath)
	const folders: { folder: string; notes: number; properties: number }[] = JSON.parse(
		await askVault(vault, (core, location) => core.plainFolders(location, most)),
	)
	return folders.map(({ folder, ...counts }) => ({
		...counts,
		folderPath: joinPath(vaultPath, folder),
		label: folder,
	}))
}

/** `null` when the folder is not a database. */
export async function readDatabasePage(
	vaultPath: string,
	folderPath: string,
	view: string | null,
	search: string,
): Promise<DatabasePage | null> {
	const [{ relative, vault }, reader] = await Promise.all([
		inVault(vaultPath, folderPath),
		describeReader(vaultPath),
	])
	const text = await askVault(vault, (core, location) =>
		core.databasePage(location, relative, view, search, reader),
	)
	if (text === null) return null
	const page: DatabasePage = JSON.parse(text)
	return {
		...page,
		rows: page.rows.map((row) => ({ ...row, path: joinPath(vaultPath, row.path) })),
	}
}

/** Returns the path of a new note that shows in this group of the view. */
export async function addDatabaseRow(
	vaultPath: string,
	folderPath: string,
	place: { view: string; group: string | null; template: string | null },
): Promise<string> {
	const [{ relative, vault }, reader] = await Promise.all([
		inVault(vaultPath, folderPath),
		describeReader(vaultPath),
	])
	const path = await askVault(vault, (core, location) =>
		core.addDatabaseRow(location, relative, place.view, place.group, place.template, reader),
	)
	return joinPath(vaultPath, path)
}

export interface NewDatabase {
	parentPath: string
	name: string
	/** The text of a preset. */
	preset: string
	hasSamples: boolean
}

export async function createDatabaseFolder(
	vaultPath: string,
	{ parentPath, name, preset, hasSamples }: NewDatabase,
): Promise<{ folderPath: string; files: string[]; hasNewProperties: boolean }> {
	const { relative, vault } = await inVault(vaultPath, parentPath)
	const made: { folder: string; files: string[]; schema: boolean } = JSON.parse(
		await askVault(vault, (core, location) =>
			core.createDatabase(location, relative, name, preset, hasSamples),
		),
	)
	return {
		files: made.files.map((file) => joinPath(vaultPath, file)),
		folderPath: joinPath(vaultPath, made.folder),
		hasNewProperties: made.schema,
	}
}

/** A note that has the views of a folder but not its name. */
export async function findDetachedDatabase(
	vaultPath: string,
	folderPath: string,
): Promise<string | null> {
	const { relative, vault } = await inVault(vaultPath, folderPath)
	const note = await askVault(vault, (core, location) => core.detachedDatabase(location, relative))
	return note === null ? null : joinPath(vaultPath, note)
}

/** The text of a note without the values that the app writes itself. */
export async function readRowTemplate(vaultPath: string, notePath: string): Promise<string> {
	const { relative, vault } = await inVault(vaultPath, notePath)
	return askVault(vault, (core, location) => core.rowTemplate(location, relative))
}

/** The database as people can share it. Without `hint`, the text of its note describes it. */
export async function readSharedDatabase(
	vaultPath: string,
	folderPath: string,
	what: { hint: string | null; hasTemplates: boolean; hasExamples: boolean },
): Promise<DatabasePreset> {
	const { relative, vault } = await inVault(vaultPath, folderPath)
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.databasePreset(location, relative, what.hint, what.hasTemplates, what.hasExamples),
		),
	)
}

/** The properties that the notes around this one have in common, when they are a database. */
export async function readSharedProperties(
	vaultPath: string,
	notePath: string,
): Promise<PropertyDefinition[]> {
	const { relative, vault } = await inVault(vaultPath, notePath)
	return JSON.parse(
		await askVault(vault, (core, location) => core.sharedProperties(location, relative)),
	)
}

/** `view` is the one that the change added. */
export function changeDatabase(
	text: string,
	change: DatabaseChange,
): { text: string; view: string | null } {
	return JSON.parse(askCoreNow((core) => core.changeDatabase(text, JSON.stringify(change))))
}

export function isDatabaseText(text: string): boolean {
	return askCoreNow((core) => core.isDatabaseText(text))
}

/** What a new database can start with, the empty one first. */
export function readDatabasePresets(): DatabasePreset[] {
	return JSON.parse(askCoreNow((core) => core.databasePresets()))
}

/** `null` when the text is not a preset that this version can read. */
export function readDatabasePreset(text: string): DatabasePreset | null {
	const preset = askCoreNow((core) => core.readDatabasePreset(text))
	return preset === null ? null : JSON.parse(preset)
}
