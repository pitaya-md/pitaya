import { useMemo } from "react"

import type { SymbolName } from "@/components/ui/Symbol"
import { useAccount, whySignedOut } from "@/features/account/account"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"
import { resolveSyncIndicatorStatus } from "@/sync/presentation"
import type { MobileColors } from "@/theme/themeLook"
import { getBaseName, joinPath } from "@/utils/paths"

const SYNCED_ICON: SymbolName = { name: "cloud-check", sf: "checkmark.icloud" }

export interface SyncStatusPresentation {
	kind: "synced" | "offline" | "error" | "working"
	icon: SymbolName
	label: string
	/** Why sync stopped. */
	reason?: string
	busy: boolean
	color: (colors: MobileColors) => string
}

export interface SyncConflictItem {
	relativePath: string
	filePath: string
	name: string
}

export function useSyncStatusPresentation(): SyncStatusPresentation {
	const account = useAccount()
	const engineState = useSyncStore((state) => state.engineState)
	const error = useSyncStore((state) => state.error)
	const limit = useSyncStore((state) => state.limit)
	const lastSyncedAt = useSyncStore((state) => state.lastSyncedAt)
	const pendingFiles = useSyncStore((state) => state.pendingFiles)
	const initialSyncProgress = useSyncStore((state) => state.initialSyncProgress)
	const initialSyncComplete = useSyncStore((state) => state.initialSyncComplete)
	const indicator = resolveSyncIndicatorStatus({
		engineState,
		error,
		limit,
		initialSyncProgress,
		initialSyncComplete,
		activeSyncCount: pendingFiles,
		lastSyncedAt,
	})
	const isStopped = engineState === "offline" || engineState === "idle"
	if (isStopped && !account.isLoading && !account.account) {
		return {
			busy: false,
			color: (colors) => colors.warningText,
			icon: { name: "triangle-warning", sf: "exclamationmark.icloud" },
			kind: "error",
			label: "Sign in to sync",
			reason: whySignedOut(account) ?? undefined,
		}
	}
	if (!indicator || indicator.kind === "synced") {
		return {
			busy: false,
			color: (colors) => colors.successText,
			icon: SYNCED_ICON,
			kind: "synced",
			label: "Synced",
		}
	}
	switch (indicator.kind) {
		case "offline":
			return {
				busy: false,
				color: (colors) => colors.warningText,
				icon: { name: "cloud-off", sf: "icloud.slash" },
				kind: "offline",
				label: "Offline",
			}
		case "error":
		case "denied":
			return {
				busy: false,
				color: (colors) => colors.destructiveText,
				icon: { name: "triangle-warning", sf: "exclamationmark.icloud" },
				kind: "error",
				label: indicator.label,
				reason: error ?? undefined,
			}
		default:
			return {
				busy: Boolean(indicator.busy),
				color: (colors) => colors.secondaryLabel,
				icon: { name: "reload", sf: "arrow.triangle.2.circlepath.icloud" },
				kind: "working",
				label: indicator.busy ? "Syncing…" : indicator.label,
			}
	}
}

/** The state of sync in one or two words, with what needs the person first. */
export function useSyncSummary(): string {
	const linked = useRemoteVaultStore((state) => state.linkedVaultId !== null)
	const enabled = useRemoteVaultStore((state) => state.syncConfig.enabled)
	const locked = useSyncStore((state) => state.vekRequired)
	const conflicts = useSyncConflictCount()
	const { label } = useSyncStatusPresentation()
	if (!linked) return "Off"
	if (!enabled) return "Paused"
	if (locked) return "Locked"
	if (conflicts > 0) return conflicts === 1 ? "1 conflict" : `${conflicts} conflicts`
	return label
}

export function useSyncConflicts(): SyncConflictItem[] {
	const conflicts = useSyncStore((state) => state.conflicts)
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	return useMemo(() => {
		if (!vaultPath) return []
		return [...conflicts]
			.sort((left, right) => left.localeCompare(right))
			.map((relativePath) => ({
				filePath: joinPath(vaultPath, relativePath),
				name: getBaseName(relativePath).replace(/\.md$/iu, ""),
				relativePath,
			}))
	}, [conflicts, vaultPath])
}

export function useSyncConflictCount(): number {
	return useSyncStore((state) => state.conflicts.length)
}
