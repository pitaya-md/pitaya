import { useBookmarksStore } from "@pitaya/core"
import { useSettingsStore } from "@pitaya/settings"

import { refreshTemplates } from "@/features/templates/templatesStore"
import { createTemplate, readTemplates } from "@/platform/templates"

export interface VaultSettingsImportInput {
	attachments?: { location: "root" | "same" | "custom"; customPath: string }
	dailyNotes?: { folder: string; format: string; templateName?: string }
	templates: { name: string; body: string }[]
	bookmarks: string[]
}

export interface VaultSettingsImportResult {
	attachments: boolean
	dailyNotes: boolean
	templates: number
	bookmarks: number
}

export interface VaultSettingsImportOptions {
	applyVaultSettings: boolean
}

const readOwnTemplates = async (vaultPath: string) => (await readTemplates(vaultPath, [])).templates

const templateName = ({ name }: { name: string }) => name.toLocaleLowerCase()

/** Those with the name of one that the vault has stay out. */
async function importTemplates(
	vaultPath: string,
	templates: VaultSettingsImportInput["templates"],
): Promise<number> {
	const names = new Set((await readOwnTemplates(vaultPath)).map(templateName))
	let created = 0
	for (const template of templates) {
		const name = templateName(template)
		if (names.has(name)) continue
		await createTemplate(vaultPath, template)
		names.add(name)
		created++
	}
	if (created > 0) await refreshTemplates()
	return created
}

async function importBookmarks(vaultPath: string, paths: readonly string[]): Promise<number> {
	const store = useBookmarksStore.getState()
	let added = 0
	for (const path of paths) {
		if (store.isBookmarked(vaultPath, path)) continue
		if (await useBookmarksStore.getState().addBookmark(vaultPath, path)) added++
	}
	return added
}

async function importDailyNotes(
	vaultPath: string,
	dailyNotes: NonNullable<VaultSettingsImportInput["dailyNotes"]>,
): Promise<void> {
	const settings = useSettingsStore.getState()
	const wanted = dailyNotes.templateName?.toLocaleLowerCase()
	const template = wanted
		? (await readOwnTemplates(vaultPath)).find((known) => templateName(known) === wanted)
		: undefined
	await settings.updateSetting("dailyNotes", "folder", dailyNotes.folder)
	await settings.updateSetting("dailyNotes", "format", dailyNotes.format)
	await settings.updateSetting("dailyNotes", "templateId", template?.id ?? "")
}

async function importAttachments(
	attachments: NonNullable<VaultSettingsImportInput["attachments"]>,
): Promise<void> {
	const settings = useSettingsStore.getState()
	await settings.updateSetting("editor", "imageStorageLocation", attachments.location)
	if (attachments.location === "custom") {
		await settings.updateSetting("editor", "imageStorageCustomPath", attachments.customPath)
	}
}

export async function applyVaultSettingsImport(
	vaultPath: string,
	input: VaultSettingsImportInput,
	options: VaultSettingsImportOptions,
): Promise<VaultSettingsImportResult> {
	const [templates, bookmarks] = await Promise.all([
		importTemplates(vaultPath, input.templates),
		importBookmarks(vaultPath, input.bookmarks),
	])
	const attachments = options.applyVaultSettings ? input.attachments : undefined
	const dailyNotes = options.applyVaultSettings ? input.dailyNotes : undefined
	if (attachments) await importAttachments(attachments)
	if (dailyNotes) await importDailyNotes(vaultPath, dailyNotes)
	return {
		attachments: attachments !== undefined,
		dailyNotes: dailyNotes !== undefined,
		templates,
		bookmarks,
	}
}
