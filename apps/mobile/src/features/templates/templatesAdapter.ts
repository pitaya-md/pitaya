import { useMemo } from "react"

import type { SymbolName } from "@/components/ui/Symbol"
import { createDatabase } from "@/features/database/databaseActions"
import { useSettings } from "@/features/settings/useSettings"
import { trackNewNote } from "@/features/templates/dailyNote"
import { getOpenedTemplate } from "@/features/templates/publicTemplates"
import {
	getTemplateSource,
	refreshTemplates,
	useLoadedTemplates,
	useTemplates,
} from "@/features/templates/templatesStore"
import type { DatabaseTemplate, TeamTemplateMeta } from "@/features/templates/templateTypes"
import { getPlatform } from "@/platform"
import {
	addPublicTemplate,
	type ListedTemplate,
	makeNoteFromTemplate,
	type Template,
	type TemplateSource,
} from "@/platform/templates"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { useVaultStore } from "@/stores/vaultStore"
import { VAULT_FILES } from "@/utils/paths"

export type { DatabaseTemplate, TeamTemplateMeta }

export interface TemplateVault {
	path: string
	name: string
}

export const BLANK_TEMPLATE_FOLDER = "Inbox"

export const TEAM_GROUP_FALLBACK = "your team"

interface EntryBase {
	key: string
	name: string
	hint: string
	icon: SymbolName
	team: TeamTemplateMeta | null
}

export interface NoteTemplateEntry extends EntryBase {
	kind: "note"
	source: TemplateSource
	/** The address of one that everyone can use, which is not in the vault yet. */
	slug: string | null
}

export interface DatabaseTemplateEntry extends EntryBase {
	kind: "database"
	database: DatabaseTemplate
}

export interface BlankTemplateEntry extends EntryBase {
	kind: "blank"
}

export type TemplateEntry = NoteTemplateEntry | DatabaseTemplateEntry | BlankTemplateEntry

export interface TemplateSection {
	key: string
	title: string
	teamGroup: string | null
	entries: TemplateEntry[]
}

const TEAM_UPDATED_FORMAT = new Intl.DateTimeFormat("en-US", { day: "numeric", month: "short" })

export function getTemplateBodyFilePath(vaultPath: string, template: Template): string {
	return `${vaultPath}/${VAULT_FILES.templates}/${template.bodyPath}`
}

function firstName(name: string): string {
	return name.split(/\s+/)[0] ?? name
}

export function isTeamTemplate(template: Template): boolean {
	return template.source === "team"
}

export function getTeamTemplateMeta(template: Template): TeamTemplateMeta | null {
	if (!isTeamTemplate(template)) return null
	return {
		groupName: template.remote?.group ?? TEAM_GROUP_FALLBACK,
		ownerName: template.remote?.sharedBy ?? "your team",
		updatedLabel: TEAM_UPDATED_FORMAT.format(new Date(template.updatedAt)),
	}
}

const NOTE_ICON: SymbolName = { name: "file-text", sf: "doc.text" }
const DATED_NOTE_ICON: SymbolName = { name: "calendar", sf: "calendar" }
const DATABASE_ICON: SymbolName = { name: "table", sf: "tablecells" }

function noteTemplateIcon(fileNamePattern: string): SymbolName {
	return fileNamePattern.includes("date.") ? DATED_NOTE_ICON : NOTE_ICON
}

function describeNoteTemplate(template: ListedTemplate, team: TeamTemplateMeta | null): string {
	if (team) return `Shared by ${firstName(team.ownerName)}`
	if (template.description) return template.description
	return [template.place.folder, template.place.file].filter(Boolean).join(" · ")
}

export function toNoteEntry(template: ListedTemplate): NoteTemplateEntry {
	const team = getTeamTemplateMeta(template)
	return {
		kind: "note",
		key: `note:${template.id}`,
		name: template.name,
		hint: describeNoteTemplate(template, team),
		icon: noteTemplateIcon(template.fileNamePattern),
		team,
		source: getTemplateSource(template),
		slug: null,
	}
}

function toDatabaseEntry(database: DatabaseTemplate): DatabaseTemplateEntry {
	return {
		kind: "database",
		key: `database:${database.id}`,
		name: database.name,
		hint: database.meta
			? `Database · shared by ${firstName(database.meta.ownerName)}`
			: `Database · ${database.preset.hint}`,
		icon: DATABASE_ICON,
		team: database.meta,
		database,
	}
}

export const BLANK_TEMPLATE_ENTRY: BlankTemplateEntry = {
	kind: "blank",
	key: "blank",
	name: "Blank note",
	hint: BLANK_TEMPLATE_FOLDER,
	icon: NOTE_ICON,
	team: null,
}

export function useTeamDatabaseTemplates(): DatabaseTemplate[] {
	const databases = useTemplates().teamDatabases
	return useMemo(
		() =>
			databases.map((shared) => ({
				id: shared.id,
				name: shared.name,
				defaultName: shared.name,
				defaultFolder: shared.groupName ?? "",
				meta: {
					groupName: shared.groupName ?? TEAM_GROUP_FALLBACK,
					ownerName: shared.ownerName,
					updatedLabel: "",
				},
				preset: shared,
				previewRows: [],
			})),
		[databases],
	)
}

export function useVaultTemplates(): {
	vault: TemplateVault | null
	templates: ListedTemplate[]
	recent: string[]
	loading: boolean
} {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const vaultName = useVaultStore((state) => state.vault?.name ?? null)
	const { loading, recent, templates } = useLoadedTemplates()
	const vault = useMemo(
		() => (vaultPath && vaultName ? { name: vaultName, path: vaultPath } : null),
		[vaultName, vaultPath],
	)

	return { loading, recent, templates, vault }
}

function matchesQuery(name: string, query: string): boolean {
	return name.toLocaleLowerCase().includes(query)
}

export function useTemplateSections(query: string): {
	vault: TemplateVault | null
	sections: TemplateSection[]
} {
	const { recent, templates, vault } = useVaultTemplates()
	const databases = useTeamDatabaseTemplates()
	const showTeam = useSettings((settings) => settings.templates.showTeam)

	const sections = useMemo<TemplateSection[]>(() => {
		if (!vault) return []
		const normalized = query.trim().toLocaleLowerCase()
		const shown = templates.filter((template) => showTeam || !isTeamTemplate(template))
		const matching = shown.filter((template) => matchesQuery(template.name, normalized))
		const recentNotes = normalized
			? []
			: recent.flatMap((id) => shown.find((template) => template.id === id) ?? [])
		const others = matching.filter((template) => !recentNotes.includes(template))
		const team = others.filter(isTeamTemplate)
		const own = others.filter((template) => !isTeamTemplate(template))
		const teamDatabases = showTeam
			? databases.filter((database) => !normalized || matchesQuery(database.name, normalized))
			: []
		const teamGroup =
			team[0]?.remote?.group ??
			teamDatabases[0]?.meta?.groupName ??
			TEAM_GROUP_FALLBACK
		const blank =
			!normalized || matchesQuery(BLANK_TEMPLATE_ENTRY.name, normalized)
				? [BLANK_TEMPLATE_ENTRY]
				: []

		if (normalized) {
			const entries = [
				...team.map(toNoteEntry),
				...teamDatabases.map(toDatabaseEntry),
				...own.map(toNoteEntry),
				...blank,
			]
			return entries.length > 0
				? [{ entries, key: "results", teamGroup: null, title: "Templates" }]
				: []
		}

		return [
			{ entries: recentNotes.map(toNoteEntry), key: "recent", teamGroup: null, title: "Recent" },
			{
				entries: [...team.map(toNoteEntry), ...teamDatabases.map(toDatabaseEntry)],
				key: "team",
				teamGroup,
				title: `From ${teamGroup}`,
			},
			{ entries: [...own.map(toNoteEntry), ...blank], key: "all", teamGroup: null, title: "All" },
		].filter((section) => section.entries.length > 0)
	}, [databases, query, recent, showTeam, templates, vault])

	return { sections, vault }
}

export function resolveMarketplaceEntry(
	marketplaceId: string,
	templates: ListedTemplate[],
	teamDatabases: DatabaseTemplate[],
): TemplateEntry | null {
	const installed = templates.find((template) => template.remote?.id === marketplaceId)
	if (installed) return toNoteEntry(installed)
	const teamDatabase = teamDatabases.find(
		(database) => database.id === marketplaceId || database.id === `team-${marketplaceId}`,
	)
	if (teamDatabase) return toDatabaseEntry(teamDatabase)
	const opened = getOpenedTemplate(marketplaceId)
	if (opened?.database) {
		return toDatabaseEntry({
			id: `market-${marketplaceId}`,
			name: opened.template.name,
			defaultName: opened.template.name,
			defaultFolder: "",
			meta: null,
			preset: opened.database,
			previewRows: [],
		})
	}
	if (!opened?.note) return null
	const { template } = opened.note
	return {
		kind: "note",
		key: `market:${marketplaceId}`,
		name: template.name,
		hint: template.targetFolderPattern,
		icon: noteTemplateIcon(template.fileNamePattern),
		team: null,
		source: opened.note,
		slug: marketplaceId,
	}
}

export interface CreateFromTemplateInput {
	title: string
	folder: string
	/** Only for a blank note. */
	fileName: string
}

export type CreatedFromTemplate =
	| { kind: "note"; path: string }
	| { kind: "database"; path: string }

function joinVaultPath(vaultPath: string, folder: string): string {
	const trimmed = folder.trim().replace(/^\/+|\/+$/g, "")
	return trimmed ? `${vaultPath}/${trimmed}` : vaultPath
}

async function ensureFolder(path: string): Promise<void> {
	await getPlatform()
		.fs.createDir(path)
		.catch(() => undefined)
}

/** Returns the template as the vault has it. */
export async function addOpenedTemplate(vaultPath: string, slug: string): Promise<Template> {
	const opened = getOpenedTemplate(slug)
	if (!opened) throw new Error("This template is not open")
	const template = await addPublicTemplate(vaultPath, opened)
	await refreshTemplates()
	return template
}

export async function createFromTemplateEntry(
	vault: TemplateVault,
	entry: TemplateEntry,
	input: CreateFromTemplateInput,
): Promise<CreatedFromTemplate> {
	const parentPath = joinVaultPath(vault.path, input.folder)
	const vaultStore = useVaultStore.getState()

	if (entry.kind === "database") {
		const path = await createDatabase({
			name: input.title.trim() || entry.database.defaultName,
			parentPath,
			preset: entry.database.preset.text,
			hasSamples: false,
		})
		await vaultStore.refreshFiles()
		return { kind: "database", path }
	}

	if (entry.kind === "blank") {
		await ensureFolder(parentPath)
		const path = await vaultStore.createFile(parentPath, input.fileName.trim() || "Untitled")
		return { kind: "note", path }
	}

	assertVaultPathWritable(parentPath, true)
	const source =
		entry.slug === null
			? entry.source
			: { template: await addOpenedTemplate(vault.path, entry.slug) }
	const path = await makeNoteFromTemplate(vault.path, source, {
		folder: input.folder.trim(),
		title: input.title,
	})
	await trackNewNote(path)
	void refreshTemplates()
	return { kind: "note", path }
}
