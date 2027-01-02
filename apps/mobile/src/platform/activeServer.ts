import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { resolveSyncServerUrl } from "@/sync/serverConfig"

/** The server that the open vault syncs with. */
export function activeServerUrl(): string {
	return resolveSyncServerUrl(useRemoteVaultStore.getState().syncConfig)
}
