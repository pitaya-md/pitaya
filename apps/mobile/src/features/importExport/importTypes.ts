import type { ImportFile, ImportPreview } from "@/platform/imports"

export type ConflictPolicy = "both" | "skip"

export type CsvMode = "table" | "database"

export type DetectChoice = "obs" | "open" | "files"

export type ObsidianMode = "copy" | "open"

export type FilePreview = ImportPreview | { message: string }

export interface ImportDestination {
	label: string
	/** A folder of the vault, which is empty for the vault itself. */
	folder: string
}

export interface PlannedFile {
	file: ImportFile
	label: string
	name: string
	isDatabase: boolean
	notes: number
	isSkipped: boolean
}

export interface ImportResult {
	rows: { label: string; ok: boolean }[]
	createdPaths: string[]
	notes: number
}
