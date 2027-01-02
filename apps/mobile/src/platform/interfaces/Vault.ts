import type { FileEntry } from "./FileSystem"

export type { FileEntry }

export interface VaultMetadata {
	uuid: string
	path: string
	name: string
	fileCount: number
	displayPath?: string | null
}

export interface VaultRegistryEntry {
	uuid: string
	path: string
	name: string
	lastOpened: number
	displayPath?: string | null
}

export interface VaultRegistryPatch {
	path?: string
}

export interface Vault {
	openVault(path: string): Promise<VaultMetadata>
	scanVault(path: string): Promise<FileEntry[]>
	getVaultMetadata(path: string): Promise<VaultMetadata>
	readVaultRegistry(): Promise<VaultRegistryEntry[]>
	updateVaultRegistry(uuid: string, path: string, name: string): Promise<void>
	removeFromVaultRegistry(uuid: string): Promise<void>
	patchVaultRegistry?(uuid: string, patch: VaultRegistryPatch): Promise<void>
	getDefaultVaultLocation?(): Promise<string>
	createVaultFolder?(parentPath: string | null, name: string): Promise<string>
	pathExists?(path: string): Promise<boolean>
}
