import type { VaultRegistryEntry } from "@pitaya/platform"

import { DEFAULT_VAULT_COLOR } from "@/features/onboarding/vaultAppearance"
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
	color: string
	folder: PickedVaultFolder | null
	mode: "keep" | "sync" | null
	/** The id of a vault of the server, or `NEW_REMOTE`. */
	remoteId: string | null
	remote: ServerVault | null
	newRemoteName: string
	protection: Protection
	entry: VaultRegistryEntry | null
	busy: boolean
}

export function createAddVaultState(
	start: AddVaultPath | "choose",
	remoteId: string | null,
): AddVaultState {
	const path = start === "choose" ? null : start
	return {
		busy: false,
		color: DEFAULT_VAULT_COLOR,
		entry: null,
		folder: null,
		mode: path === "download" ? "sync" : null,
		name: "",
		newRemoteName: "",
		path,
		protection: "standard",
		remote: null,
		remoteId,
	}
}

export function isNewRemote(state: AddVaultState): boolean {
	return state.remoteId === NEW_REMOTE
}

export function localVaultName(state: AddVaultState): string {
	if (state.path === "download") return state.remote?.name ?? ""
	return state.name.trim()
}
