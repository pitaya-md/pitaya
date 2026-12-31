import { presentSheet } from "@/features/navigation/routes"

export function openDatabaseViewOptions(folderPath: string, viewId: string | undefined): void {
	presentSheet("db-view-options", { folderPath, viewId })
}

export function openNewDatabase(params?: {
	parentPath?: string
	start?: "blank" | "folder"
}): void {
	presentSheet("db-new", params)
}

export function readParam(value: string | string[] | undefined): string | undefined {
	return Array.isArray(value) ? value[0] : value
}
