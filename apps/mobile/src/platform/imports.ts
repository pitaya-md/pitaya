import { joinPath } from "@pitaya/platform/utils"

import { PitayaNative } from "../../modules/pitaya-native"
import { askCore, askCoreNow } from "./core"
import { askVault, toCorePath } from "./coreVaults"
import { getDiskLocation, pickDeviceFolder } from "./vaultRoots"

/** A file outside of the vault. */
export interface ImportFile {
	path: string
	name: string
	/** Without one it cannot be imported. */
	kind: "csv" | "html" | "pdf" | null
	/** How many a CSV file has below its header. */
	rows: number
}

export interface ImportFolder {
	/** On the disk. The folder is only read and is no vault of the app. */
	path: string
	uri: string
	name: string
	/** Whether Obsidian ever opened it. */
	isObsidian: boolean
	notes: number
	attachments: number
	templates: number
	bookmarks: number
	files: ImportFile[]
}

export interface ImportRows {
	header: string[]
	/** Only the first ones. */
	rows: string[][]
	total: number
}

export type ImportPreview = { rows: ImportRows } | { text: string } | { pages: string[] }

export interface WantedFile {
	path: string
	/** The name of the note or of the folder. */
	name: string
	/** Makes every row of a CSV file a note. */
	isDatabase?: boolean
}

export interface MadeFile {
	/** Absent when the file did not come. */
	path: string | null
	notes: number
	problem: string | null
}

export interface ObsidianImport {
	notes: number
	attachments: number
	applied: {
		templates: number
		bookmarks: number
		properties: number
		/** `note`, or a slash and a folder of the vault. */
		attachments: string | null
		dailyNotes: string | null
	}
	findings: { text: string; count: number; examples: string }[]
	leftOut: { path: string; reason: string }[]
}

/** The phone writes each file quickly, so the screen does not need more. */
const PROGRESS_INTERVAL = 250

async function readPdf(path: string): Promise<string[]> {
	if (!PitayaNative) throw new Error("This needs the Pitaya app, not Expo Go.")
	return PitayaNative.extractPdfText(`file://${path.split("/").map(encodeURIComponent).join("/")}`)
}

/** `uri` is that of a file that a person picked. */
export async function inspectImportFile(uri: string): Promise<ImportFile> {
	const location = getDiskLocation(uri)
	if (location === null) throw new Error("This file is not on the disk")
	return JSON.parse(await askCore((core) => core.inspectImportFile(location)))
}

export async function pickImportFolder(): Promise<ImportFolder | null> {
	const uri = await pickDeviceFolder()
	const location = uri === null ? null : getDiskLocation(uri)
	if (location === null) return null
	return { ...JSON.parse(await askCore((core) => core.inspectImportFolder(location))), uri }
}

export async function previewImportFile({ kind, path }: ImportFile): Promise<ImportPreview> {
	if (kind === "pdf") return { pages: await readPdf(path) }
	return JSON.parse(await askCore((core) => core.previewImportFile(path)))
}

/** Nothing that is in the vault changes: a name that is taken gets a number. */
export async function importFiles(
	vaultPath: string,
	folder: string,
	files: readonly WantedFile[],
): Promise<MadeFile[]> {
	const vault = await toCorePath(vaultPath)
	const read = files.map(async (file) => {
		if (!file.path.toLowerCase().endsWith(".pdf")) return file
		const pages = await readPdf(file.path).catch((error) => {
			console.warn("[import] a PDF was not read:", error)
			return []
		})
		return { ...file, pages }
	})
	const wanted = JSON.stringify(await Promise.all(read))
	return JSON.parse(
		await askVault(vault, (core, location) => core.importFiles(location, folder, wanted)),
	)
}

/** Copies a file from outside of the vault into `folder`, and returns its path there. */
export async function addFile(folder: string, name: string, location: string): Promise<string> {
	const target = await toCorePath(folder)
	const path = await askVault(target, (core, vault) =>
		core.addFile(vault, target.path, name, location),
	)
	return joinPath(target.root.logicalPath, path)
}

/** Copies an Obsidian vault into a new folder. Returns nothing when a person cancelled it. */
export async function importObsidian(
	vaultPath: string,
	options: { from: string; folder: string; usesSettings: boolean },
	onProgress: (done: number) => void,
): Promise<ObsidianImport | null> {
	const vault = await toCorePath(vaultPath)
	const timer = setInterval(
		() => onProgress(askCoreNow((core) => core.importedFiles())),
		PROGRESS_INTERVAL,
	)
	try {
		const answer = await askVault(vault, (core, location) =>
			core.importObsidian(location, options.from, options.folder, options.usesSettings),
		)
		return answer === null ? null : JSON.parse(answer)
	} finally {
		clearInterval(timer)
	}
}

export function cancelImport(): void {
	askCoreNow((core) => core.cancelImport())
}

/** Takes over the settings that Obsidian left in this vault itself. */
export async function takeObsidianSettings(vaultPath: string): Promise<ObsidianImport> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(await askVault(vault, (core, location) => core.useObsidianSettings(location)))
}

/** The title as a name that every system takes for a file. */
export function portableName(title: string): string {
	return askCoreNow((core) => core.portableName(title))
}
