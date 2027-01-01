import type {
	PublicTemplate,
	SharedTemplate,
	TemplateAudience,
	NewTemplate,
} from "../../modules/pitaya-core"
import { activeServerUrl } from "./activeServer"
import { askCore, askCoreNow } from "./core"
import { askVault, toCorePath } from "./coreVaults"

export type { PublicTemplate, SharedTemplate, TemplateAudience }

/** As the vault keeps it. Folder and name can have values, such as `{{ note.title }}`. */
export interface Template {
	id: string
	name: string
	description?: string
	/** The file with the text, from the folder of the templates. */
	bodyPath: string
	targetFolderPattern: string
	fileNamePattern: string
	customPlaceholders?: Record<string, string>
	askName?: boolean
	source?: "vault" | "team" | "link" | "market"
	remote?: { id: string; version: number; sharedBy?: string; group?: string }
	lastUsedAt?: string
	createdAt: string
	updatedAt: string
}

/** One of the team or the marketplace comes with its text. The vault has the text of the others. */
export interface TemplateSource {
	template: Template
	body?: string
}

/** Where a template puts a note, in words. */
export interface TemplatePlace {
	folder: string
	/** Without `.md`. */
	file: string
}

export type ListedTemplate = Template & { place: TemplatePlace }

/** Where the server has what this vault shares. */
export interface TemplateShare {
	shareId: string
	audience: TemplateAudience
	groupId: string | null
	link: string | null
}

export interface TemplateList {
	/** Those of the vault, then those of the team. */
	templates: ListedTemplate[]
	/** The ids of the last ones that were used. */
	recent: string[]
	shares: Record<string, TemplateShare>
}

export interface TemplatePage {
	/** `placeholder` when a value of the template gives it. */
	properties: { key: string; value: string; placeholder: boolean }[]
	body: string
}

export type NotePreview = TemplatePlace & TemplatePage

export interface NoteRequest {
	title: string
	/** `null` for the folder of the template. */
	folder: string | null
}

export interface DailyNotes {
	folder: string
	format: string
	templateId: string
}

export const timeZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone

export async function readTemplates(vaultPath: string, team: Template[]): Promise<TemplateList> {
	const vault = await toCorePath(vaultPath)
	const list = await askVault(vault, (core, location) =>
		core.templates(location, JSON.stringify(team), timeZone()),
	)
	return JSON.parse(list)
}

export async function createTemplate(
	vaultPath: string,
	draft: { name: string; body: string },
): Promise<Template> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(
		await askVault(vault, (core, location) => core.createTemplate(location, JSON.stringify(draft))),
	)
}

export async function placeTemplate(
	vaultPath: string,
	id: string,
	{ folder, file }: TemplatePlace,
): Promise<void> {
	const vault = await toCorePath(vaultPath)
	await askVault(vault, (core, location) => core.placeTemplate(location, id, folder, file))
}

export async function deleteTemplate(vaultPath: string, id: string): Promise<void> {
	const vault = await toCorePath(vaultPath)
	await askVault(vault, (core, location) => core.deleteTemplate(location, id))
}

export async function addPublicTemplate(
	vaultPath: string,
	{ content, template }: { content: string; template: PublicTemplate },
): Promise<Template> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.addPublicTemplate(location, content, template.slug, template.version),
		),
	)
}

export async function readTemplatePlace(
	vaultPath: string,
	template: Template,
	title: string,
): Promise<TemplatePlace> {
	const vault = await toCorePath(vaultPath)
	const text = JSON.stringify(template)
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.templatePlace(location, text, title, timeZone()),
		),
	)
}

/** What the values of a template give now, by their expression. */
export async function readTemplateExamples(
	vaultPath: string,
	template: Template,
): Promise<Record<string, string>> {
	const vault = await toCorePath(vaultPath)
	const text = JSON.stringify(template)
	const examples: { expression: string; example: string }[] = JSON.parse(
		await askVault(vault, (core, location) =>
			core.templateExamples(location, text, template.name, timeZone()),
		),
	)
	return Object.fromEntries(examples.map(({ example, expression }) => [expression, example]))
}

/** The note that a template would make now, without making it. */
export async function previewTemplate(
	vaultPath: string,
	source: TemplateSource,
	request: NoteRequest,
): Promise<NotePreview> {
	const vault = await toCorePath(vaultPath)
	const [from, asked] = [JSON.stringify(source), JSON.stringify(request)]
	return JSON.parse(
		await askVault(vault, (core, location) =>
			core.previewTemplate(location, from, asked, timeZone()),
		),
	)
}

/** Returns the path of the note. */
export async function makeNoteFromTemplate(
	vaultPath: string,
	source: TemplateSource,
	request: NoteRequest,
): Promise<string> {
	const vault = await toCorePath(vaultPath)
	const [from, asked] = [JSON.stringify(source), JSON.stringify(request)]
	const path = await askVault(vault, (core, location) =>
		core.noteFromTemplate(location, from, asked, timeZone()),
	)
	return `${vaultPath}/${path}`
}

/** The text of a note with a template at `offset` of its body, or at the end. */
export async function insertTemplate(
	notePath: string,
	text: string,
	source: TemplateSource,
	title: string,
	offset: number | null,
): Promise<string> {
	const note = await toCorePath(notePath)
	const from = JSON.stringify(source)
	return askVault(note, (core, vault) =>
		core.insertTemplate(vault, from, text, title, offset, timeZone()),
	)
}

/** The path of the note of today, whether it exists or not. */
export async function findDailyNote(vaultPath: string, settings: DailyNotes): Promise<string> {
	const vault = await toCorePath(vaultPath)
	const path = await askVault(vault, (core, location) =>
		core.dailyNotePath(location, JSON.stringify(settings), timeZone()),
	)
	return `${vaultPath}/${path}`
}

/** Finds the note of today or makes it. */
export async function makeDailyNote(
	vaultPath: string,
	settings: DailyNotes,
): Promise<{ path: string; isNew: boolean }> {
	const vault = await toCorePath(vaultPath)
	const note: { path: string; isNew: boolean } = JSON.parse(
		await askVault(vault, (core, location) =>
			core.openDailyNote(location, JSON.stringify(settings), timeZone()),
		),
	)
	return { ...note, path: `${vaultPath}/${note.path}` }
}

/** The text of a template with its values in words. */
export function readTemplatePage(text: string): TemplatePage {
	return JSON.parse(askCoreNow((core) => core.templatePage(text)))
}

/** `null` when it is of a database. */
export function readTeamTemplate(
	content: string,
	shared: Pick<SharedTemplate, "groupName" | "id" | "ownerName" | "updatedAt" | "version">,
): (TemplateSource & { body: string }) | null {
	const remote = {
		group: shared.groupName ?? undefined,
		id: shared.id,
		sharedBy: shared.ownerName || undefined,
		version: shared.version,
	}
	const template = askCoreNow((core) =>
		core.readTeamTemplate(content, JSON.stringify(remote), shared.updatedAt),
	)
	return template === null ? null : JSON.parse(template)
}

/** The preset of a shared database, as text. `null` when it is a note template. */
export function readSharedPreset(content: string): string | null {
	return askCoreNow((core) => core.readSharedPreset(content))
}

export function listTeamTemplates(vaultId: string): Promise<SharedTemplate[]> {
	return askCore((core) => core.teamTemplates(activeServerUrl(), vaultId))
}

export function fetchTeamTemplate(vaultId: string, id: string): Promise<string> {
	return askCore((core) => core.teamTemplateContent(activeServerUrl(), vaultId, id))
}

export function listPublicTemplates(): Promise<PublicTemplate[]> {
	return askCore((core) => core.publicTemplates(activeServerUrl()))
}

export function openPublicTemplate(
	slug: string,
): Promise<{ template: PublicTemplate; content: string }> {
	return askCore((core) => core.openPublicTemplate(activeServerUrl(), slug))
}

/** Shares the database of a folder, or changes what it shares already. */
export async function shareDatabase(
	vaultPath: string,
	folderPath: string,
	vaultId: string,
	preset: string,
	known: TemplateShare | undefined,
	input: Omit<NewTemplate, "content" | "kind">,
): Promise<SharedTemplate> {
	const template: NewTemplate = {
		...input,
		content: askCoreNow((core) => core.sharePreset(preset)),
		kind: "database",
	}
	const shared = await askCore((core) =>
		known
			? core.changeSharedTemplate(activeServerUrl(), vaultId, known.shareId, template)
			: core.shareTemplate(activeServerUrl(), vaultId, template),
	)
	const { audience, groupId, id, link } = shared
	const share: TemplateShare = { audience, groupId, link, shareId: id }
	const folder = await toCorePath(folderPath)
	await askVault(folder, (core, location) =>
		core.rememberSharedDatabase(location, folder.path, JSON.stringify(share)),
	)
	return shared
}
