import { getPlatform, type SharedNoteBundle } from "@pitaya/platform"
import { joinPath } from "@pitaya/platform/utils"
import { useNoteSharesStore } from "../stores/noteSharesStore"
import { useRemoteVaultStore } from "../stores/remoteVaultStore"
import { useSyncLogStore } from "../stores/syncLogStore"
import { useVaultStore } from "../stores/vaultStore"
import { resolveSyncServerUrl } from "./serverConfig"

export type BuildSharedNoteBundle = (filePath: string) => Promise<SharedNoteBundle>

const REPUBLISH_DELAY_MS = 3_000
const REFRESH_DELAY_MS = 1_000

async function refreshShares(vaultId: string | null): Promise<void> {
	const shares = useNoteSharesStore.getState()
	if (!vaultId) {
		shares.clear()
		return
	}
	const serverUrl = resolveSyncServerUrl(useRemoteVaultStore.getState().syncConfig)
	const capabilities = await getPlatform().account.getCapabilities(serverUrl)
	if (!capabilities.features.publicLinks) return
	await shares.fetchShares(vaultId)
}

async function republish(
	path: string,
	buildSharedNoteBundle: BuildSharedNoteBundle,
): Promise<void> {
	const { vaultId, sharesByPath, publishAgain, fetchShares } = useNoteSharesStore.getState()
	const vaultPath = useVaultStore.getState().vault?.path
	const share = sharesByPath[path]
	if (!vaultId || !vaultPath || !share?.link) return
	const bundle = await buildSharedNoteBundle(joinPath(vaultPath, path))
	try {
		await publishAgain(share, bundle)
	} catch (error) {
		await fetchShares(vaultId).catch(() => {})
		throw error
	}
}

export function startLiveNoteShares(buildSharedNoteBundle: BuildSharedNoteBundle): () => void {
	const timers = new Map<string, ReturnType<typeof setTimeout>>()
	const schedule = (key: string, delay: number, task: () => Promise<void>) => {
		clearTimeout(timers.get(key))
		timers.set(
			key,
			setTimeout(() => {
				timers.delete(key)
				void task().catch((error) => {
					useSyncLogStore
						.getState()
						.log(
							"warn",
							`Shared note update failed: ${error instanceof Error ? error.message : String(error)}`,
						)
				})
			}, delay),
		)
	}

	void refreshShares(useRemoteVaultStore.getState().linkedVaultId).catch(() => {})
	const unsubscribeVault = useRemoteVaultStore.subscribe((state, previous) => {
		if (state.linkedVaultId !== previous.linkedVaultId) {
			void refreshShares(state.linkedVaultId).catch(() => {})
		}
	})

	const unsubscribeSync = getPlatform().sync.onActivity(({ path, kind }) => {
		if (kind === "uploaded" || kind === "merged") {
			if (useNoteSharesStore.getState().sharesByPath[path]) {
				schedule(path, REPUBLISH_DELAY_MS, () => republish(path, buildSharedNoteBundle))
			}
			return
		}
		if (kind === "renamedThere" || kind === "deletedThere") {
			schedule("refresh", REFRESH_DELAY_MS, () =>
				refreshShares(useRemoteVaultStore.getState().linkedVaultId),
			)
		}
	})

	return () => {
		unsubscribeVault()
		unsubscribeSync()
		for (const timer of timers.values()) clearTimeout(timer)
	}
}
