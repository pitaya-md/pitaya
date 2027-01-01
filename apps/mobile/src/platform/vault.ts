import type { FileEntry, Platform, VaultMetadata } from "@pitaya/platform"
import {
	compareFileEntries,
	isHiddenVaultPath,
	readOrCreateVaultFile,
	type VaultTextIo,
} from "@pitaya/platform/vault"
import { Directory, Paths } from "expo-file-system"

import type { VaultIdentity } from "../../modules/pitaya-core"
import { normalizeUri } from "./appStorage"
import { askVault, type CorePath, scanCoreVault } from "./coreVaults"
import { isNotFoundError } from "./errors"
import { readTextFile, writeTextFile } from "./fs"
import { isMobileVaultLogicalPath } from "./mobile-vault-paths"
import { normalizeFileEntry, routeStoragePath } from "./pathResolver"
import { vaultRegistryApi } from "./registry"
import { openSettings } from "./settingsState"
import {
	createInternalVaultRoot,
	getDirectoryName,
	getMobileVaultAccess,
	getRootFolderName,
} from "./vaultRoots"

const mobileVaultTextIo: VaultTextIo = {
	createId: () => crypto.randomUUID(),
	isNotFound: isNotFoundError,
	readText: readTextFile,
	writeText: writeTextFile,
}

function scanAppStorageDirectory(directory: Directory, files: FileEntry[]): void {
	for (const entry of directory.list()) {
		if (isHiddenVaultPath(entry.name)) continue
		const fileEntry = normalizeFileEntry(entry, normalizeUri(entry.uri))
		files.push(fileEntry)
		if (fileEntry.isDir) {
			scanAppStorageDirectory(new Directory(fileEntry.path), files)
		}
	}
}

function scanVault(path: string): Promise<FileEntry[]> {
	return routeStoragePath(path, "vault.scanVault", {
		core: async (vault) => (await scanCoreVault(vault)).sort(compareFileEntries),
		appStorage: (appStoragePath) => {
			const files: FileEntry[] = []
			scanAppStorageDirectory(new Directory(appStoragePath), files)
			return files.sort(compareFileEntries)
		},
	})
}

async function countVaultFiles(vaultPath: string): Promise<number> {
	return (await scanVault(vaultPath)).filter((file) => !file.isDir).length
}

interface VaultLocation {
	folderName: string
	identity: Pick<VaultIdentity, "id" | "name">
	vaultPath: string
}

async function describeCoreVault(vault: CorePath): Promise<VaultLocation> {
	return {
		folderName: getRootFolderName(vault.root),
		identity: await askVault(vault, (core, location) => core.vaultIdentity(location)),
		vaultPath: vault.root.logicalPath,
	}
}

async function describeVault(path: string, countFiles: boolean): Promise<VaultMetadata> {
	const { folderName, identity, vaultPath } = await routeStoragePath<VaultLocation>(
		path,
		"vault.getVaultMetadata",
		{
			core: describeCoreVault,
			appStorage: async (appStoragePath) => {
				const info = Paths.info(appStoragePath)
				if (!info.exists || !info.isDirectory) {
					throw new Error(`Vault path does not exist or is not a directory: ${path}`)
				}
				return {
					folderName: getDirectoryName(appStoragePath),
					identity: await readOrCreateVaultFile(appStoragePath, mobileVaultTextIo),
					vaultPath: appStoragePath,
				}
			},
		},
	)

	const fileCount = countFiles ? await countVaultFiles(vaultPath) : 0
	const storedName = identity.name || folderName
	const name = storedName === identity.id ? folderName : storedName
	return { displayPath: folderName, fileCount, name, path: vaultPath, uuid: identity.id }
}

async function createVaultFolder(parentPath: string | null, name: string): Promise<string> {
	if (parentPath !== null) {
		throw new Error("Pitaya Mobile creates new vaults in its own storage.")
	}
	return createInternalVaultRoot(name)
}

async function pathExists(path: string): Promise<boolean> {
	if (!isMobileVaultLogicalPath(path)) return Paths.info(path).exists
	return (await getMobileVaultAccess(path)) !== "missing"
}

export const vaultApi = {
	createVaultFolder,
	getVaultMetadata: (path) => describeVault(path, true),
	openVault: async (path) => {
		const vault = await describeVault(path, false)
		await openSettings(vault.path)
		return vault
	},
	pathExists,
	scanVault,
	...vaultRegistryApi,
} satisfies Platform["vault"]
