import { useSettingsStore } from "@pitaya/settings"
import { useBookmarksStore } from "../stores/bookmarksStore"
import { type TemplateVault, useTemplateStore } from "../stores/templateStore"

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

async function importTemplates(
	vault: TemplateVault,
	templates: VaultSettingsImportInput["templates"],
): Promise<number> {
	const store = useTemplateStore.getState()
	await store.ensureTemplatesLoaded(vault)
	const existingNames = new Set(
		useTemplateStore.getState().templates.map((template) => template.name.toLocaleLowerCase()),
	)
	let created = 0
	for (const template of templates) {
		if (existingNames.has(template.name.toLocaleLowerCase())) continue
		await store.createTemplate(vault, {
			name: template.name,
			body: template.body,
			fileNamePattern: "{{ note.title }}",
		})
		existingNames.add(template.name.toLocaleLowerCase())
		created++
	}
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
	dailyNotes: NonNullable<VaultSettingsImportInput["dailyNotes"]>,
): Promise<void> {
	const settings = useSettingsStore.getState()
	const templateName = dailyNotes.templateName?.toLocaleLowerCase()
	const template = templateName
		? useTemplateStore
				.getState()
				.templates.find((candidate) => candidate.name.toLocaleLowerCase() === templateName)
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
	vault: TemplateVault,
	input: VaultSettingsImportInput,
	options: VaultSettingsImportOptions,
): Promise<VaultSettingsImportResult> {
	const [templates, bookmarks] = await Promise.all([
		importTemplates(vault, input.templates),
		importBookmarks(vault.path, input.bookmarks),
	])
	const attachments = options.applyVaultSettings ? input.attachments : undefined
	const dailyNotes = options.applyVaultSettings ? input.dailyNotes : undefined
	if (attachments) await importAttachments(attachments)
	if (dailyNotes) await importDailyNotes(dailyNotes)
	return {
		attachments: attachments !== undefined,
		dailyNotes: dailyNotes !== undefined,
		templates,
		bookmarks,
	}
}
