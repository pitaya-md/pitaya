import type { VaultRegistryEntry } from "@pitaya/platform"

import type { Protection, ServerVault } from "@/features/vault/serverVaults"

export type AddVaultPath = "create" | "open" | "download"

export const NEW_REMOTE = "new"

export interface PickedVaultFolder {
	path: string
	name: string
}

export interface AddVaultState {
	path: AddVaultPath | null
	name: string
	folder: PickedVaultFolder | null
	mode: "keep" | "sync" | null
	/** The id of a vault of the server, or `NEW_REMOTE`. */
	remoteId: string | null
	remote: ServerVault | null
	newRemoteName: string
	protection: Protection
	entry: VaultRegistryEntry | null
	busy: boolean
	usesObsidian: boolean
}

export function createAddVaultState(
	start: AddVaultPath | "choose",
	remoteId: string | null,
): AddVaultState {
	const path = start === "choose" ? null : start
	return {
		busy: false,
		entry: null,
		folder: null,
		mode: path === "download" ? "sync" : null,
		name: "",
		newRemoteName: "",
		path,
		protection: "standard",
		remote: null,
		remoteId,
		usesObsidian: true,
	}
}

let pendingFolder: PickedVaultFolder | null = null

export function rememberPickedFolder(folder: PickedVaultFolder): void {
	pendingFolder = folder
}

export function takePickedFolder(): PickedVaultFolder | null {
	const folder = pendingFolder
	pendingFolder = null
	return folder
}

export function isNewRemote(state: AddVaultState): boolean {
	return state.remoteId === NEW_REMOTE
}

export function localVaultName(state: AddVaultState): string {
	if (state.path === "download") return state.remote?.name ?? ""
	return state.name.trim()
}
