import type { FileEntry } from "@pitaya/platform"
import { getParentPath, joinPath, splitExtension } from "@pitaya/platform/utils"

import type {
	ConflictPolicy,
	CsvMode,
	ImportDestination,
	ObsidianMode,
	PlannedFile,
} from "@/features/importExport/importTypes"
import { type ImportFile, portableName } from "@/platform/imports"

export function formatCount(value: number): string {
	return value.toLocaleString("en-US")
}

export function todayFolderName(): string {
	return new Date().toISOString().slice(0, 10)
}

export function buildDestinations(
	vaultPath: string,
	files: readonly FileEntry[],
): ImportDestination[] {
	const topLevelFolders = files
		.filter(
			(file) => file.isDir && getParentPath(file.path) === vaultPath && !file.name.startsWith("."),
		)
		.map((file) => ({ folder: file.name, label: file.name }))
		.sort((left, right) => left.label.localeCompare(right.label))
	const imported = `Imported/${todayFolderName()}`
	return [
		{ label: `Imported / ${todayFolderName()}`, folder: imported },
		{ label: "Vault root", folder: "" },
		...topLevelFolders.filter((folder) => folder.folder !== "Imported"),
	]
}

export function destinationPath(vaultPath: string, { folder }: ImportDestination): string {
	return folder ? joinPath(vaultPath, folder) : vaultPath
}

/** The import makes a folder of its own, so a name that is taken gets a number. */
export function newFolderName(
	title: string,
	vaultPath: string,
	files: readonly FileEntry[],
): string {
	const name = portableName(title)
	const taken = existingNames(vaultPath, { folder: "", label: "" }, files)
	let free = name
	for (let number = 2; taken.has(free.toLowerCase()); number += 1) free = `${name} ${number}`
	return free
}

function existingNames(
	vaultPath: string,
	destination: ImportDestination,
	files: readonly FileEntry[],
) {
	const folder = destinationPath(vaultPath, destination)
	return new Set(
		files
			.filter((file) => getParentPath(file.path) === folder)
			.map((file) => file.name.toLowerCase()),
	)
}

function planFile(file: ImportFile, csvMode: CsvMode, isSkipping: boolean, taken: Set<string>) {
	const name = portableName(splitExtension(file.name).baseName)
	const isDatabase = file.kind === "csv" && csvMode === "database"
	const plan = { file, isDatabase, isSkipped: false, name, notes: isDatabase ? file.rows : 1 }
	const skipped = (label: string) => ({ ...plan, isSkipped: true, label, notes: 0 })
	if (!file.kind) return skipped("Not supported · export it as PDF")
	const shown = isDatabase ? name : `${name}.md`
	if (taken.has(shown.toLowerCase())) {
		return isSkipping
			? skipped("Already in the vault")
			: { ...plan, label: `${shown} · name taken, gets a number` }
	}
	taken.add(shown.toLowerCase())
	if (isDatabase) {
		return { ...plan, label: `${shown}/ · database, ${formatCount(plan.notes)} notes` }
	}
	return { ...plan, label: file.kind === "csv" ? `${shown} · table` : shown }
}

export function planImport(input: {
	files: readonly ImportFile[]
	destination: ImportDestination
	conflict: ConflictPolicy
	csvMode: CsvMode
	vaultPath: string
	vaultFiles: readonly FileEntry[]
}): PlannedFile[] {
	const taken = existingNames(input.vaultPath, input.destination, input.vaultFiles)
	return input.files.map((file) =>
		planFile(file, input.csvMode, input.conflict === "skip", taken),
	)
}

export function countPlannedNotes(plans: readonly PlannedFile[]): number {
	return plans.reduce((total, plan) => total + plan.notes, 0)
}

export function obsidianTitle(mode: ObsidianMode): string {
	return mode === "copy" ? "Import from Obsidian" : "Open an Obsidian vault"
}

export function previewPathLabel(
	plan: PlannedFile | undefined,
	destination: ImportDestination,
): string {
	if (!plan || plan.isSkipped) return "Not imported"
	return `${destination.label} / ${plan.name}${plan.isDatabase ? "" : ".md"}`
}
