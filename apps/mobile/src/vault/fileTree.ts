import type { FileEntry } from "@/platform"
import { canWriteVaultPath, canWriteVaultTree } from "@/stores/accessStore"
import {
	getParentPath,
	isPathOrDescendant,
	normalizePath,
	stripMarkdownExtension,
} from "@/utils/paths"

export interface FileTreeNode {
	name: string
	path: string
	isDir: boolean
	children: FileTreeNode[]
	isDatabase?: boolean
}

export interface MovableEntry {
	path: string
	isDir: boolean
}

export interface MoveDestination {
	label: string
	path: string
}

export function getFileTreeNodeTitle(node: Pick<FileTreeNode, "name" | "isDir">): string {
	return node.isDir ? node.name : stripMarkdownExtension(node.name) || node.name
}

export function canMoveEntryTo(entry: MovableEntry, targetParentPath: string): boolean {
	const targetPath = normalizePath(targetParentPath)
	if (targetPath === getParentPath(entry.path) || targetPath === entry.path) return false
	if (entry.isDir && isPathOrDescendant(targetPath, entry.path)) return false
	return canWriteVaultTree(entry.path, entry.isDir) && canWriteVaultPath(targetPath, true)
}

export function getMoveDestinations(
	files: readonly FileEntry[],
	entry: MovableEntry | null,
	vault: { path: string; name: string } | null,
): MoveDestination[] {
	if (!entry || !vault) return []
	const destinations: MoveDestination[] = [
		{ label: vault.name, path: vault.path },
		...files.flatMap((file) =>
			file.isDir && file.path !== vault.path ? [{ label: file.name, path: file.path }] : [],
		),
	]
	return destinations.filter((destination) => canMoveEntryTo(entry, destination.path))
}
