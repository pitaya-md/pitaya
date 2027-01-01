import type { FileEntry, FileMetadata } from "@pitaya/platform"
import { joinPath, normalizePath, toVaultRelativePath } from "@pitaya/platform/utils"
import { toFileEntry } from "@pitaya/platform/vault"

import type { PitayaCoreModule, VaultEntry } from "../../modules/pitaya-core"
import { askCore, CoreProblem } from "./core"
import { hasFolderAccess } from "./deviceFolders"
import { MobileReauthorizationRequiredError } from "./errors"
import {
	findMobileVaultRootByPath,
	getDiskLocation,
	getMobileVaultAccess,
	getRootFolderName,
	type MobileVaultRootRecord,
	rememberActualUri,
} from "./vaultRoots"

/** A file or folder of a vault that the core reads and writes. `path` is relative to the vault. */
export interface CorePath {
	location: string
	path: string
	root: MobileVaultRootRecord
}

/**
 * Without the permission, Android shows a folder outside the app with only some of its files. They
 * must not look deleted, so such a vault does not open at all.
 */
export async function toCorePath(logicalPath: string): Promise<CorePath> {
	const root = await findMobileVaultRootByPath(logicalPath)
	const location = getDiskLocation(root.directoryUri)
	if (location === null || (root.location === "external" && !hasFolderAccess())) {
		throw new MobileReauthorizationRequiredError(root.logicalPath, getRootFolderName(root))
	}
	const path = toVaultRelativePath(normalizePath(logicalPath), root.logicalPath)
	if (path === null) throw new Error(`${logicalPath} is not inside ${root.logicalPath}`)
	return { location, path, root }
}

export async function askVault<T>(
	{ location, root }: CorePath,
	ask: (core: PitayaCoreModule, vault: string) => Promise<T>,
): Promise<T> {
	try {
		return await askCore((core) => ask(core, location))
	} catch (error) {
		const isUnreachable =
			error instanceof CoreProblem &&
			(error.kind === "vault" || error.kind === "missing") &&
			(await getMobileVaultAccess(root.logicalPath)) === "needsAccess"
		if (!isUnreachable) throw error
		throw new MobileReauthorizationRequiredError(root.logicalPath, getRootFolderName(root), {
			cause: error,
		})
	}
}

export function toCoreFileEntry({ root }: CorePath, entry: VaultEntry): FileEntry {
	const path = joinPath(root.logicalPath, entry.path)
	return toFileEntry({
		isDir: entry.isFolder,
		mtimeMs: entry.modified,
		name: entry.path.slice(entry.path.lastIndexOf("/") + 1),
		path,
		size: entry.size,
	})
}

export function toCoreFileMetadata(file: { created: number; modified: number }): FileMetadata {
	return { createdAt: file.created, modifiedAt: file.modified }
}

export async function scanCoreVault(vault: CorePath): Promise<FileEntry[]> {
	const entries = await askVault(vault, (core, location) => core.vaultEntries(location))
	return entries.map((entry) => {
		const file = toCoreFileEntry(vault, entry)
		if (entry.diskPath !== null) {
			const segments = entry.diskPath.split("/").map(encodeURIComponent)
			rememberActualUri(file.path, [vault.root.directoryUri, ...segments].join("/"))
		}
		return file
	})
}
