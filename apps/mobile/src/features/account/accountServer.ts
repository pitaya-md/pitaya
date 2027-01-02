import { File } from "expo-file-system"
import { useSyncExternalStore } from "react"

import { atomicWriteAppStorageFile, ensureAppDirectory, joinUri } from "@/platform/appStorage"
import { askCore } from "@/platform/core"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useVaultStore } from "@/stores/vaultStore"
import {
	CLOUD_SERVER_LABEL,
	DEFAULT_CLOUD_SYNC_SERVER_URL,
	describeServerUrl,
	resolveSyncServerUrl,
	syncServerConfig,
} from "@/sync/serverConfig"

const listeners = new Set<() => void>()
let stored: string | null | undefined

function storagePath(): string {
	return joinUri(ensureAppDirectory(), "account.json")
}

function readStored(): string | null {
	try {
		const file = new File(storagePath())
		if (!file.exists) return null
		const { server } = JSON.parse(file.textSync()) as { server?: unknown }
		return typeof server === "string" && server ? server : null
	} catch (error) {
		console.warn("[Account server could not be read]", error)
		return null
	}
}

function chosenServer(): string | null {
	if (stored === undefined) stored = readStored()
	return stored
}

/** The address of the server of the account. */
export function getAccountServer(): string {
	return chosenServer() ?? DEFAULT_CLOUD_SYNC_SERVER_URL
}

export function subscribeAccountServer(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function useAccountServer(): string {
	return useSyncExternalStore(subscribeAccountServer, getAccountServer, getAccountServer)
}

/** Checks that a Pitaya server answers there. Signs nobody out: each server keeps its account. */
export async function chooseServer(address: string): Promise<void> {
	const server = await askCore((core) => core.checkServer(address))
	if (server !== chosenServer()) {
		await atomicWriteAppStorageFile(storagePath(), JSON.stringify({ server }))
		stored = server
		for (const listener of listeners) listener()
	}
	await alignVaultServer()
}

export function isCloudServer(server: string): boolean {
	return server === DEFAULT_CLOUD_SYNC_SERVER_URL
}

export function serverLabel(server: string): string {
	return isCloudServer(server) ? CLOUD_SERVER_LABEL : describeServerUrl(server)
}

/** A vault that syncs nowhere follows the server of the account. A linked one keeps its own. */
async function alignVaultServer(): Promise<void> {
	const server = chosenServer()
	if (!server) return
	const vaultPath = useVaultStore.getState().vault?.path
	const remote = useRemoteVaultStore.getState()
	if (vaultPath) await remote.loadLink(vaultPath)
	const { linkedVaultId, syncConfig } = useRemoteVaultStore.getState()
	if (linkedVaultId || resolveSyncServerUrl(syncConfig) === server) return
	const { selfHosted, serverUrl } = syncServerConfig(server)
	if (!vaultPath) {
		useRemoteVaultStore.setState({ syncConfig: { ...syncConfig, selfHosted, serverUrl } })
		return
	}
	await remote.updateSyncConfigValue(vaultPath, "serverUrl", serverUrl)
	await remote.updateSyncConfigValue(vaultPath, "selfHosted", selfHosted)
}

function alignInBackground(): void {
	alignVaultServer().catch((error: unknown) =>
		console.error("[Server of the vault could not be set]", error),
	)
}

export function startAccountServerSync(): () => void {
	alignInBackground()
	const unsubscribes = [
		useVaultStore.subscribe((state, previousState) => {
			if (state.vault?.path !== previousState.vault?.path) alignInBackground()
		}),
		useRemoteVaultStore.subscribe((state, previousState) => {
			if (state.syncConfig === previousState.syncConfig) return
			if (!useVaultStore.getState().vault) alignInBackground()
		}),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}
