import type { FileEntry, FileSnapshot, Platform, TextFileRead } from "@pitaya/platform"
import { hashBytes } from "@pitaya/platform/hash"
import { getBaseName, joinPath, normalizePath, toVaultRelativePath } from "@pitaya/platform/utils"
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
import {
	askVault,
	type CorePath,
	findCorePath,
	getNoteHistory,
	toCoreFileEntry,
	toCoreFileMetadata,
} from "./coreVaults"
import { isNotFoundError } from "./errors"
import { isMobileVaultLogicalPath } from "./mobile-vault-paths"
import {
	getActualEntryMetadata,
	getEntryMetadata,
	getMobileParentPath,
	normalizeFileEntry,
	resolveEntry,
	resolveLogicalDirectory,
	resolveLogicalFile,
	routeStoragePath,
} from "./pathResolver"
import { notifyLocalFileChange } from "./syncSignals"
import {
	findEntry,
	findMobileVaultRootByPath,
	forgetActualUri,
	listDirectoryEntries,
	rememberActualUri,
} from "./vaultRoots"
import { watcherApi } from "./watcher"

type FileContent = string | Uint8Array

function getProviderMimeType(path: string): string {
	return path.toLowerCase().endsWith(".md") ? "text/markdown" : "application/octet-stream"
}

export async function writeLogicalFile(path: string, content: FileContent): Promise<File> {
	const { file } = await resolveLogicalFile(path, {
		create: true,
		mimeType: getProviderMimeType(path),
	})
	await file.write(content)
	return file
}

function readText(path: string, operation: string): Promise<string> {
	return routeStoragePath(path, operation, {
		core: async (file) =>
			(await askVault(file, (core, vault) => core.readText(vault, file.path))).text,
		vault: async (logicalPath) => (await resolveLogicalFile(logicalPath)).file.text(),
		appStorage: (appStoragePath) => getExistingAppStorageFile(appStoragePath, operation).text(),
	})
}

function readBytes(path: string, operation: string): Promise<Uint8Array> {
	return routeStoragePath<Uint8Array>(path, operation, {
		core: (file) => askVault(file, (core, vault) => core.readBytes(vault, file.path)),
		vault: async (logicalPath) => (await resolveLogicalFile(logicalPath)).file.bytes(),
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
		vault: async (logicalPath) => {
			await writeLogicalFile(logicalPath, content)
		},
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
	notifyLocalFileChange(path)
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
		vault: async (logicalPath) => {
			await resolveLogicalDirectory(logicalPath, { create: true })
		},
		appStorage: (appStoragePath) => {
			ensureDirectory(new Directory(appStoragePath))
		},
	})
}

async function moveProviderEntry(
	entry: File | Directory,
	parentDirectory: Directory,
	name: string,
): Promise<void> {
	if (entry.name === name) {
		await entry.move(parentDirectory, { overwrite: false })
		return
	}
	if (entry instanceof Directory) {
		const target = parentDirectory.createDirectory(name)
		for (const child of entry.list()) await child.move(target, { overwrite: false })
		entry.delete()
		return
	}
	const bytes = await entry.bytes()
	const target = parentDirectory.createFile(name, getProviderMimeType(name))
	await target.write(bytes)
	if (target.size !== bytes.byteLength) {
		target.delete()
		throw new Error(`Could not copy ${entry.name} to ${name}`)
	}
	entry.delete()
}

function createDestinationEntry(
	parentDirectory: Directory,
	path: string,
	isDir: boolean,
): Directory | File {
	const name = getBaseName(path)
	return isDir ? new Directory(parentDirectory, name) : new File(parentDirectory, name)
}

export async function renameFile(
	oldPath: string,
	newPath: string,
	options?: { overwrite?: boolean },
): Promise<void> {
	const source = await resolveEntry(oldPath)
	const supportedOldPath = assertSupportedPath(oldPath, "fs.renameFile")
	const supportedNewPath = assertSupportedPath(newPath, "fs.renameFile")
	if (isMobileVaultLogicalPath(supportedOldPath) !== isMobileVaultLogicalPath(supportedNewPath)) {
		throw new Error("Cannot move files between mobile vault roots and app storage")
	}

	if (isMobileVaultLogicalPath(supportedNewPath)) {
		const destinationParent = await resolveLogicalDirectory(getMobileParentPath(supportedNewPath), {
			create: true,
		})
		const destinationEntry = findEntry(
			destinationParent.directory,
			getBaseName(supportedNewPath),
			await findMobileVaultRootByPath(supportedNewPath),
		)
		if (destinationEntry && supportedOldPath !== supportedNewPath) {
			if (!options?.overwrite) throw new Error("Destination already exists")
			destinationEntry.delete()
		}

		if (source.entry.uri.startsWith("content://")) {
			await moveProviderEntry(
				source.entry,
				destinationParent.directory,
				getBaseName(supportedNewPath),
			)
		} else {
			await source.entry.move(
				createDestinationEntry(destinationParent.directory, supportedNewPath, source.isDir),
				{ overwrite: false },
			)
		}
		forgetActualUri(supportedOldPath)
		return
	}

	const sourceInfo = Paths.info(supportedOldPath)
	const destinationInfo = Paths.info(supportedNewPath)

	if (!sourceInfo.exists) {
		throw new Error(`Source path does not exist: ${oldPath}`)
	}
	if (destinationInfo.exists && supportedOldPath !== supportedNewPath) {
		throw new Error("Destination already exists")
	}

	ensureParentDirectory(supportedNewPath)
	if (sourceInfo.isDirectory) {
		await new Directory(supportedOldPath).move(new Directory(supportedNewPath), {
			overwrite: false,
		})
		return
	}

	await new File(supportedOldPath).move(new File(supportedNewPath), { overwrite: false })
}

async function renameEntry(oldPath: string, newPath: string): Promise<void> {
	const [from, to] = await Promise.all(
		[oldPath, newPath].map((path) => {
			const supportedPath = assertSupportedPath(path, "fs.renameFile")
			return isMobileVaultLogicalPath(supportedPath) ? findCorePath(supportedPath) : null
		}),
	)
	if (!from || !to) return renameFile(oldPath, newPath)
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
		vault: async (logicalPath) => {
			const root = await findMobileVaultRootByPath(logicalPath)
			const directory = await resolveLogicalDirectory(logicalPath)
			const entries: FileEntry[] = []
			for (const { name, entry } of listDirectoryEntries(directory.directory, root)) {
				if (isHiddenVaultPath(name)) continue
				const entryPath = joinPath(directory.logicalPath ?? root.logicalPath, name)
				entries.push(normalizeFileEntry(entry, entryPath))
				rememberActualUri(entryPath, entry.uri)
			}
			return entries.sort(compareFileEntries)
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

async function deleteResolvedEntry(path: string): Promise<void> {
	const { entry } = await resolveEntry(path)
	entry.delete()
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
		paths.length > 0 && isMobileVaultLogicalPath(paths[0]) ? await findCorePath(paths[0]) : null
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
				notifyLocalFileChange(path)
			},
			vault: async (logicalPath) => {
				await writeLogicalFile(logicalPath, content)
				notifyLocalFileChange(logicalPath)
			},
			appStorage: (appStoragePath) => atomicWriteAppStorageFile(appStoragePath, content),
		}),
	createDir,
	deleteFile: async (path) => {
		await routeStoragePath(path, "fs.deleteFile", {
			core: (entry) => askVault(entry, (core, vault) => core.deleteEntry(vault, entry.path)),
			vault: deleteResolvedEntry,
			appStorage: deleteResolvedEntry,
		})
		forgetActualUri(path)
		notifyLocalFileChange(path, true)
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
			vault: async (logicalPath) => getEntryMetadata((await resolveEntry(logicalPath)).entry),
			appStorage: getActualEntryMetadata,
		}),
	getNoteHistory,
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
			vault: async (logicalPath) => {
				const { file } = await resolveLogicalFile(logicalPath)
				return snapshotFromContent(await file.text(), getEntryMetadata(file))
			},
			appStorage: async (appStoragePath) => {
				const file = getExistingAppStorageFile(appStoragePath, "fs.readFileSnapshot")
				return snapshotFromContent(await file.text(), getEntryMetadata(file))
			},
		}),
	renameFile: async (oldPath, newPath) => {
		await renameEntry(oldPath, newPath)
		notifyLocalFileChange(oldPath, true)
		notifyLocalFileChange(newPath)
	},
	writeBinaryFile: async (path, data) => {
		await writeContent(path, data, "fs.writeBinaryFile")
		notifyLocalFileChange(path)
	},
	writeFile: writeTextFile,
	writeFileSnapshot: async (path, content) => {
		const snapshot = await routeStoragePath<FileSnapshot>(path, "fs.writeFile", {
			core: async (note) => {
				const file = await askVault(note, (core, vault) =>
					core.writeText(vault, note.path, content, true),
				)
				return { content, hash: file.revision, metadata: toCoreFileMetadata(file) }
			},
			vault: async (logicalPath) =>
				snapshotFromContent(
					content,
					getEntryMetadata(await writeLogicalFile(logicalPath, content)),
				),
			appStorage: async (appStoragePath) =>
				snapshotFromContent(
					content,
					getEntryMetadata(await writeAppStorageFile(appStoragePath, content)),
				),
		})
		notifyLocalFileChange(path)
		return snapshot
	},
	...watcherApi,
} satisfies Platform["fs"]
