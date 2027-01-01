import { getPlatform } from "@pitaya/platform"
import { joinPath } from "@pitaya/platform/utils"

/** A file or a folder that is directly in the folder that may become a vault. */
export interface FolderItem {
	isFolder: boolean
	name: string
	notes: number
}

export interface FolderContents {
	isEmpty: boolean
	isObsidian: boolean
	isPartial: boolean
	isVault: boolean
	items: FolderItem[]
	notes: number
}

const MOST_FILES = 100_000

function isNote(name: string): boolean {
	return name.toLowerCase().endsWith(".md")
}

/**
 * What is in a folder that may become a vault. The scan of the phone leaves hidden names out, so
 * Obsidian and an existing Pitaya vault are asked by their own paths.
 */
export async function readFolderContents(folderPath: string): Promise<FolderContents> {
	const vault = getPlatform().vault
	const [files, isObsidian, isVault] = await Promise.all([
		vault.scanVault(folderPath),
		vault.pathExists?.(joinPath(folderPath, ".obsidian")) ?? Promise.resolve(false),
		vault.pathExists?.(joinPath(folderPath, ".pitaya/vault.json")) ?? Promise.resolve(false),
	])
	const top = new Map<string, FolderItem>()
	let seen = 0
	for (const file of files) {
		if (seen >= MOST_FILES) break
		seen += 1
		const relative = file.path.slice(folderPath.length).replace(/^\/+/u, "")
		const name = relative.split("/")[0]
		if (!name || name.startsWith(".")) continue
		const item = top.get(name) ?? { isFolder: false, name, notes: 0 }
		if (!relative.includes("/")) item.isFolder = file.isDir
		if (!file.isDir && isNote(file.name)) item.notes += 1
		top.set(name, item)
	}
	const items = [...top.values()].sort((left, right) => {
		if (left.isFolder !== right.isFolder) return left.isFolder ? -1 : 1
		return left.name.localeCompare(right.name)
	})
	return {
		isEmpty: items.length === 0,
		isObsidian,
		isPartial: files.length > MOST_FILES,
		isVault,
		items,
		notes: items.reduce((sum, item) => sum + item.notes, 0),
	}
}

export function folderCountLabel(contents: FolderContents, hidden: ReadonlySet<string>): string {
	const shown = contents.items.filter((item) => !hidden.has(item.name))
	const notes = shown.reduce((sum, item) => sum + item.notes, 0)
	const start = contents.isPartial ? "at least " : ""
	const itemWord = contents.items.length === 1 ? "item" : "items"
	const noteWord = notes === 1 ? "note" : "notes"
	return `${shown.length} of ${contents.items.length} ${itemWord}, ${start}${notes} ${noteWord}`
}

export function itemDetail(item: FolderItem): string {
	if (item.isFolder) return item.notes === 0 ? "No notes" : `${item.notes} ${item.notes === 1 ? "note" : "notes"}`
	return item.notes > 0 || isNote(item.name) ? "Note" : "File"
}
