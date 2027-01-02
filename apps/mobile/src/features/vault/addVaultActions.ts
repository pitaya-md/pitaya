import { Alert } from "react-native"

import { getAccountServer } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import {
	type AddVaultState,
	isNewRemote,
	localVaultName,
	type PickedVaultFolder,
} from "@/features/vault/addVaultState"
import {
	openNewServerVault,
	openServerVault,
	type ServerVault,
} from "@/features/vault/serverVaults"
import { showVaultError } from "@/features/vault/vaultErrors"
import { getPlatform, type VaultRegistryEntry } from "@/platform"
import { getMobileVaultFolderName } from "@/platform/vaultAccess"
import { createDefaultSyncPreferences } from "@/sync/syncRules"
import { createVaultFolder, linkVaultFolder, registerVaultFolder } from "@/vault/addVault"
import { resolvePickedFolder } from "@/vault/vaultSession"

export type AddVaultPatch = (patch: Partial<AddVaultState>) => void

export type PickFolderResult =
	| { kind: "picked"; folder: PickedVaultFolder }
	| { kind: "existing"; entry: VaultRegistryEntry }
	| { kind: "cancelled" }

export async function pickVaultFolder(patch: AddVaultPatch): Promise<PickFolderResult> {
	patch({ busy: true })
	try {
		const folderPath = await getPlatform().dialog.pickFolder()
		if (!folderPath) return { kind: "cancelled" }
		const picked = await resolvePickedFolder(folderPath)
		if (picked.kind === "existing") return { entry: picked.entry, kind: "existing" }
		const name = (await getMobileVaultFolderName(folderPath)) ?? ""
		const folder = { name, path: folderPath }
		patch({ folder, name, path: "open" })
		return { folder, kind: "picked" }
	} catch (error) {
		showVaultError("Couldn't open the folder", error)
		return { kind: "cancelled" }
	} finally {
		patch({ busy: false })
	}
}

async function ensureEntry(
	state: AddVaultState,
	patch: AddVaultPatch,
): Promise<VaultRegistryEntry> {
	if (state.entry) return state.entry
	const name = localVaultName(state) || "Vault"
	const folderPath =
		state.path === "open" && state.folder ? state.folder.path : await createVaultFolder(null, name)
	const entry = await registerVaultFolder(folderPath, {
		name,
		syncPreferences: createDefaultSyncPreferences(),
	})
	patch({ entry })
	return entry
}

export async function finishLocalVault(
	state: AddVaultState,
	patch: AddVaultPatch,
): Promise<VaultRegistryEntry | null> {
	patch({ busy: true, mode: "keep" })
	try {
		return await ensureEntry(state, patch)
	} catch (error) {
		showVaultError("Couldn't add the vault", error)
		return null
	} finally {
		patch({ busy: false })
	}
}

export type SyncedVaultResult = "done" | "keys" | "failed"

export interface SyncedVaultDone {
	entry: VaultRegistryEntry | null
	result: SyncedVaultResult
}

/** Gives `keys` when this device has to unlock the private vaults first. Call it again after that. */
export async function finishSyncedVault(
	state: AddVaultState,
	patch: AddVaultPatch,
): Promise<SyncedVaultDone> {
	patch({ busy: true })
	try {
		const remote = await openRemote(state)
		if (!remote) return { entry: null, result: "keys" }
		patch({ remote, remoteId: remote.id })
		const entry = await ensureEntry({ ...state, remote }, patch)
		await linkVaultFolder(entry.path, remote.id, getAccountServer())
		return { entry, result: "done" }
	} catch (error) {
		Alert.alert("Couldn't set up sync", describeProblem(error))
		return { entry: null, result: "failed" }
	} finally {
		patch({ busy: false })
	}
}

async function openRemote(state: AddVaultState): Promise<ServerVault | null> {
	if (!isNewRemote(state)) return state.remote && (await openServerVault(state.remote))
	const name = state.newRemoteName.trim() || localVaultName(state)
	return await openNewServerVault({ name, protection: state.protection })
}
