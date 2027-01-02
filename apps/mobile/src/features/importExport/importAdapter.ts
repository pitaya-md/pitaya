import { refreshBookmarks } from "@/features/bookmarks/bookmarksStore"
import type {
	FilePreview,
	ImportDestination,
	ImportResult,
	ObsidianMode,
	PlannedFile,
} from "@/features/importExport/importTypes"
import { refreshTemplates } from "@/features/templates/templatesStore"
import { getPlatform } from "@/platform"
import {
	type ImportFile,
	importFiles,
	type ImportFolder,
	importObsidian,
	inspectImportFile,
	type ObsidianImport,
	previewImportFile,
	takeObsidianSettings,
} from "@/platform/imports"
import { refreshSettings } from "@/platform/settingsState"
import { registerDeviceFolder } from "@/platform/vaultRoots"
import { useVaultStore } from "@/stores/vaultStore"
import { getBaseName, joinPath } from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"
import { registerVaultFolder } from "@/vault/addVault"
import { openVaultSession } from "@/vault/vaultSession"

const FILTERS = [{ extensions: ["csv", "html", "htm", "pdf"], name: "CSV, HTML and PDF" }]

function openVaultPath(): string {
	const { vault } = useVaultStore.getState()
	if (!vault) throw new Error("Open a vault before importing.")
	return vault.path
}

export async function pickImportFiles(): Promise<ImportFile[]> {
	const paths = await getPlatform().dialog.pickFiles({ filters: FILTERS, title: "Import files" })
	return Promise.all(paths.map(inspectImportFile))
}

export async function previewFile(file: ImportFile): Promise<FilePreview> {
	if (!file.kind) return { message: "This file isn’t supported. Export it as PDF and add it again." }
	try {
		return await previewImportFile(file)
	} catch (error) {
		return { message: getErrorMessage(error) }
	}
}

export async function runFileImport(
	plans: readonly PlannedFile[],
	destination: ImportDestination,
): Promise<ImportResult> {
	const vaultPath = openVaultPath()
	const wanted = plans.filter((plan) => !plan.isSkipped)
	const files = wanted.map(({ file, isDatabase, name }) => ({ isDatabase, name, path: file.path }))
	const made = await importFiles(vaultPath, destination.folder, files)
	await useVaultStore.getState().refreshFiles()
	const became = new Map(wanted.map((plan, index) => [plan, made[index]]))
	return {
		createdPaths: made.flatMap(({ path }) => (path ? [joinPath(vaultPath, path)] : [])),
		notes: made.reduce((total, { notes }) => total + notes, 0),
		rows: plans.map((plan) => {
			const file = became.get(plan)
			if (file?.path) {
				return { label: `${getBaseName(file.path)}${plan.isDatabase ? "/" : ""}`, ok: true }
			}
			return { label: `${plan.file.name}: ${file?.problem ?? "skipped"}`, ok: false }
		}),
	}
}

/** Returns the files that are still there. */
export async function undoFileImport({ createdPaths }: ImportResult): Promise<string[]> {
	const { deleteFile, refreshFiles } = useVaultStore.getState()
	const deleted = await Promise.allSettled(createdPaths.map((path) => deleteFile(path)))
	await refreshFiles()
	return createdPaths.filter((_, index) => deleted[index].status === "rejected")
}

/** Returns nothing when a person cancelled it. */
export async function runObsidianImport(
	from: ImportFolder,
	mode: ObsidianMode,
	options: { folder: string; usesSettings: boolean },
	onProgress: (done: number) => void,
): Promise<ObsidianImport | null> {
	if (mode === "open") {
		const path = await registerDeviceFolder(from.uri)
		await registerVaultFolder(path, { name: from.name })
		await openVaultSession(path)
	}
	const vaultPath = openVaultPath()
	const came =
		mode === "open"
			? await takeObsidianSettings(vaultPath)
			: await importObsidian(vaultPath, { ...options, from: from.path }, onProgress)
	if (!came) {
		await useVaultStore.getState().refreshFiles()
		return null
	}
	await Promise.all([
		useVaultStore.getState().refreshFiles(),
		refreshBookmarks(),
		refreshSettings(),
		refreshTemplates(),
	])
	return came
}
