import type { FileEntry, FileSnapshot, Platform, TextFileRead } from "@pitaya/platform"
import { hashBytes } from "@pitaya/platform/hash"
import { joinPath, normalizePath, toVaultRelativePath } from "@pitaya/platform/utils"
import {
	archiveEntrySegments,
	compareFileEntries,
	isHiddenVaultPath,
	snapshotFromContent,
} from "@pitaya/platform/vault"
import { Directory, File, Paths } from "expo-file-system"
import { unzipSync } from "fflate"

import {
	assertSupportedPath,
	atomicWriteAppStorageFile,
	ensureDirectory,
	ensureParentDirectory,
	getExistingAppStorageFile,
	normalizeUri,
	writeAppStorageFile,
} from "./appStorage"
import { askCore } from "./core"
import {
	askVault,
	type CorePath,
	toCoreFileEntry,
	toCoreFileMetadata,
	toCorePath,
} from "./coreVaults"
import { keepNoteVersion } from "./noteVersions"
import { isNotFoundError } from "./errors"
import { isMobileVaultLogicalPath } from "./mobile-vault-paths"
import {
	getActualEntryMetadata,
	getEntryMetadata,
	normalizeFileEntry,
	resolveEntry,
	routeStoragePath,
} from "./pathResolver"
import { forgetActualUri } from "./vaultRoots"
import { watcherApi } from "./watcher"

type FileContent = string | Uint8Array

function readText(path: string, operation: string): Promise<string> {
	return routeStoragePath(path, operation, {
		core: async (file) =>
			(await askVault(file, (core, vault) => core.readText(vault, file.path))).text,
		appStorage: (appStoragePath) => getExistingAppStorageFile(appStoragePath, operation).text(),
	})
}

function readBytes(path: string, operation: string): Promise<Uint8Array> {
	return routeStoragePath<Uint8Array>(path, operation, {
		core: (file) => askVault(file, (core, vault) => core.readBytes(vault, file.path)),
		appStorage: (appStoragePath) => getExistingAppStorageFile(appStoragePath, operation).bytes(),
	})
}

async function writeCoreFile(file: CorePath, content: FileContent): Promise<void> {
	await askVault<unknown>(file, (core, vault) =>
		typeof content === "string"
			? core.writeText(vault, file.path, content, false)
			: core.writeBytes(vault, file.path, content),
	)
}

function writeContent(path: string, content: FileContent, operation: string): Promise<void> {
	return routeStoragePath(path, operation, {
		core: (file) => writeCoreFile(file, content),
		appStorage: async (appStoragePath) => {
			await writeAppStorageFile(appStoragePath, content)
		},
	})
}

export function readTextFile(path: string): Promise<string> {
	return readText(path, "fs.readFile")
}

export async function writeTextFile(path: string, content: string): Promise<void> {
	await writeContent(path, content, "fs.writeFile")
}

export async function readOptionalTextFile(path: string): Promise<string | null> {
	try {
		return await readTextFile(path)
	} catch (error) {
		if (isNotFoundError(error)) return null
		throw error
	}
}

async function fetchBytes(url: string): Promise<Uint8Array> {
	const response = await fetch(url)
	if (!response.ok) throw new Error(`Download failed: ${response.status}`)
	return new Uint8Array(await response.arrayBuffer())
}

async function downloadAndExtract(url: string, destDir: string): Promise<void> {
	const archive = unzipSync(await fetchBytes(url))
	await createDir(destDir)
	for (const [entryName, data] of Object.entries(archive)) {
		if (entryName.endsWith("/")) continue
		const segments = archiveEntrySegments(entryName)
		if (segments.length === 0) continue
		await writeContent(joinPath(destDir, segments.join("/")), data, "fs.downloadAndExtract")
	}
}

function createDir(path: string): Promise<void> {
	return routeStoragePath(path, "fs.createDir", {
		core: (folder) => askVault(folder, (core, vault) => core.createFolder(vault, folder.path)),
		appStorage: (appStoragePath) => {
			ensureDirectory(new Directory(appStoragePath))
		},
	})
}

async function renameInAppStorage(oldPath: string, newPath: string): Promise<void> {
	const source = Paths.info(oldPath)
	if (!source.exists) throw new Error(`Source path does not exist: ${oldPath}`)
	if (Paths.info(newPath).exists && oldPath !== newPath) {
		throw new Error("Destination already exists")
	}
	ensureParentDirectory(newPath)
	const options = { overwrite: false }
	if (source.isDirectory) await new Directory(oldPath).move(new Directory(newPath), options)
	else await new File(oldPath).move(new File(newPath), options)
}

async function renameEntry(oldPath: string, newPath: string): Promise<void> {
	const [supportedOldPath, supportedNewPath] = [oldPath, newPath].map((path) =>
		assertSupportedPath(path, "fs.renameFile"),
	)
	if (isMobileVaultLogicalPath(supportedOldPath) !== isMobileVaultLogicalPath(supportedNewPath)) {
		throw new Error("Cannot move files between mobile vault roots and app storage")
	}
	if (!isMobileVaultLogicalPath(supportedOldPath)) {
		return renameInAppStorage(supportedOldPath, supportedNewPath)
	}
	const [from, to] = await Promise.all([toCorePath(supportedOldPath), toCorePath(supportedNewPath)])
	if (from.location !== to.location) throw new Error("Cannot move files between vaults")
	await askVault(from, (core, vault) => core.renameEntry(vault, from.path, to.path))
	forgetActualUri(oldPath)
}

function listDir(path: string): Promise<FileEntry[]> {
	return routeStoragePath(path, "fs.listDir", {
		core: async (folder) => {
			const entries = await askVault(folder, (core, vault) => core.listFolder(vault, folder.path))
			return entries
				.map((entry) => toCoreFileEntry(folder, entry))
				.filter((entry) => !isHiddenVaultPath(entry.name))
				.sort(compareFileEntries)
		},
		appStorage: (appStoragePath) => {
			const entries: FileEntry[] = []
			for (const entry of new Directory(appStoragePath).list()) {
				if (!isHiddenVaultPath(entry.name)) {
					entries.push(normalizeFileEntry(entry, normalizeUri(entry.uri)))
				}
			}
			return entries.sort(compareFileEntries)
		},
	})
}

async function readTextFileOrNull(path: string): Promise<TextFileRead | null> {
	try {
		const file = await resolveEntry(path)
		if (file.isDir) return null
		const content = await file.entry.text()
		return {
			content,
			modifiedAt: getEntryMetadata(file.entry).modifiedAt,
			size: file.entry.size,
		}
	} catch {
		return null
	}
}

async function readTextFiles(paths: readonly string[]): Promise<(TextFileRead | null)[]> {
	const vault =
		paths.length > 0 && isMobileVaultLogicalPath(paths[0]) ? await toCorePath(paths[0]) : null
	if (!vault) return Promise.all(paths.map(readTextFileOrNull))
	const relativePaths = paths.map(
		(path) => toVaultRelativePath(normalizePath(path), vault.root.logicalPath) ?? "",
	)
	const files = await askVault(vault, (core, location) => core.readTexts(location, relativePaths))
	return files.map(
		(file) => file && { content: file.text, modifiedAt: file.modified, size: file.size },
	)
}

export const fsApi = {
	atomicWriteFile: (path, content) =>
		routeStoragePath(path, "fs.atomicWriteFile", {
			core: async (file) => {
				await writeCoreFile(file, content)
			},
			appStorage: (appStoragePath) => atomicWriteAppStorageFile(appStoragePath, content),
		}),
	createDir,
	editFile: (path, base, content) =>
		routeStoragePath(path, "fs.editFile", {
			core: (file) =>
				askVault(file, (core, vault) => core.editText(vault, file.path, base, content)),
			appStorage: async (appStoragePath) => {
				if (((await readOptionalTextFile(appStoragePath)) ?? "") !== base) return false
				await atomicWriteAppStorageFile(appStoragePath, content)
				return true
			},
		}),
	deleteFile: async (path) => {
		await routeStoragePath(path, "fs.deleteFile", {
			core: (entry) => askVault(entry, (core, vault) => core.deleteEntry(vault, entry.path)),
			appStorage: async (appStoragePath) => {
				const { entry } = await resolveEntry(appStoragePath)
				entry.delete()
			},
		})
		forgetActualUri(path)
	},
	downloadAndExtract,
	downloadFile: async (url, destPath) => {
		await writeContent(destPath, await fetchBytes(url), "fs.downloadFile")
	},
	getFileMetadata: (path) =>
		routeStoragePath(path, "fs.getFileMetadata", {
			core: async (entry) =>
				toCoreFileMetadata(
					await askVault(entry, (core, vault) => core.statEntry(vault, entry.path)),
				),
			appStorage: getActualEntryMetadata,
		}),
	keepNoteVersion,
	hashFile: async (path) => hashBytes(await readBytes(path, "fs.hashFile")),
	listDir,
	readBinaryFile: (path) => readBytes(path, "fs.readBinaryFile"),
	readFile: readTextFile,
	readTextFiles,
	readFileSnapshot: (path) =>
		routeStoragePath<FileSnapshot>(path, "fs.readFileSnapshot", {
			core: async (note) => {
				const file = await askVault(note, (core, vault) => core.readText(vault, note.path))
				return { content: file.text, hash: file.revision, metadata: toCoreFileMetadata(file) }
			},
			appStorage: async (appStoragePath) => {
				const file = getExistingAppStorageFile(appStoragePath, "fs.readFileSnapshot")
				return snapshotFromContent(await file.text(), getEntryMetadata(file))
			},
		}),
	renameFile: async (oldPath, newPath) => {
		await renameEntry(oldPath, newPath)
	},
	writeBinaryFile: async (path, data) => {
		await writeContent(path, data, "fs.writeBinaryFile")
	},
	joinTypedText: (base, typed, current) =>
		askCore((core) => core.joinTypedText(base, typed, current)),
	writeFile: writeTextFile,
	writeFileSnapshot: async (path, content) => {
		const snapshot = await routeStoragePath<FileSnapshot>(path, "fs.writeFile", {
			core: async (note) => {
				const file = await askVault(note, (core, vault) =>
					core.writeText(vault, note.path, content, true),
				)
				return { content, hash: file.revision, metadata: toCoreFileMetadata(file) }
			},
			appStorage: async (appStoragePath) =>
				snapshotFromContent(
					content,
					getEntryMetadata(await writeAppStorageFile(appStoragePath, content)),
				),
		})
		return snapshot
	},
	...watcherApi,
} satisfies Platform["fs"]
