import {
	CURRENT_DEVICE_NAME,
	type ExcludedPathEntry,
	type LinkedRemoteVault,
	type SyncDevice,
} from "@/features/sync/syncTypes"
import type { ServerVault } from "@/features/vault/serverVaults"
import { type AccountDevice, type FileEntry, getPlatform, type SyncConfig } from "@/platform"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { type SyncLogEntry, useSyncLogStore } from "@/stores/syncLogStore"
import { useSyncStore } from "@/stores/syncStore"
import type { SyncLogItem } from "@/sync/logPresentation"
import { formatLastSyncedAt } from "@/sync/presentation"
import { getSyncServerLabel } from "@/sync/serverConfig"

export interface SyncMenuHeader {
	lastSynced: string
	server: string
}

export function getSyncMenuHeader(): SyncMenuHeader {
	return {
		lastSynced: formatLastSyncedAt(useSyncStore.getState().lastSyncedAt),
		server: getSyncServerLabel(useRemoteVaultStore.getState().syncConfig),
	}
}

export async function syncNow(): Promise<void> {
	await useSyncStore.getState().syncNow()
}

function capitalize(value: string): string {
	return value.charAt(0).toUpperCase() + value.slice(1)
}

function toLinkedRemoteVault(remote: ServerVault, config: SyncConfig): LinkedRemoteVault {
	return {
		id: remote.id,
		name: remote.name,
		serverLabel: getSyncServerLabel(config),
		role: capitalize(remote.role),
		memberCount: remote.memberCount ?? 1,
	}
}

export function resolveLinkedRemoteVault(
	remoteVaults: readonly ServerVault[],
	linkedVaultId: string | null,
	config: SyncConfig,
): LinkedRemoteVault | null {
	if (!linkedVaultId) return null
	const remote = remoteVaults.find((vault) => vault.id === linkedVaultId)
	if (remote) return toLinkedRemoteVault(remote, config)
	return {
		id: linkedVaultId,
		name: "Remote vault",
		serverLabel: getSyncServerLabel(config),
		role: "Member",
		memberCount: 1,
	}
}

export async function unlinkRemoteVault(vaultPath: string): Promise<void> {
	await useRemoteVaultStore.getState().unlinkVault(vaultPath)
}

export function listSyncDevices(
	deviceEntries: readonly AccountDevice[],
	lastSyncedAt: number | null,
): SyncDevice[] {
	return deviceEntries
		.filter((device) => !device.isRevoked)
		.map((device) => ({
			id: device.id,
			name: device.name || CURRENT_DEVICE_NAME,
			lastSyncedLabel: device.isThisOne
				? formatLastSyncedAt(lastSyncedAt)
				: device.lastSeenAt
					? formatLastSyncedAt(Date.parse(device.lastSeenAt))
					: "Not synced yet",
			isCurrent: device.isThisOne,
		}))
}

export function countSyncedNotes(files: readonly FileEntry[]): number {
	return files.filter((entry) => !entry.isDir && /\.md$/i.test(entry.name)).length
}

export function getSyncLogEntries(entries: readonly SyncLogEntry[]): SyncLogEntry[] {
	return [...entries]
}

export function clearSyncLog(): void {
	useSyncLogStore.getState().clear()
}

export function formatSyncLogTime(timestamp: number): string {
	return new Date(timestamp).toLocaleTimeString(undefined, {
		hour: "2-digit",
		minute: "2-digit",
		second: "2-digit",
		hour12: false,
	})
}

export async function copySyncLog(items: readonly SyncLogItem[]): Promise<void> {
	const text = items
		.map((item) => {
			const paths = item.paths.length ? ` (${item.paths.join(", ")})` : ""
			const detail = item.detail ? ` — ${item.detail}` : ""
			return `${formatSyncLogTime(item.timestamp)} [${item.level}] ${item.title}${paths}${detail}`
		})
		.join("\n")
	await getPlatform().clipboard.writeText(text)
}

export function inferExcludeKind(value: string): ExcludedPathEntry["kind"] {
	const normalized = value.replace(/^!/, "")
	if (/[*?[\]]/.test(normalized)) return "Pattern"
	return normalized.endsWith("/") ? "Folder" : "File"
}

export function resolveExcludedPaths(excludedPaths: readonly string[]): ExcludedPathEntry[] {
	return excludedPaths.map((value) => ({ value, kind: inferExcludeKind(value) }))
}

export async function setExcludedPath(relativePath: string, excluded: boolean): Promise<void> {
	await useSyncStore.getState().toggleExcludedPath(relativePath, excluded)
}
