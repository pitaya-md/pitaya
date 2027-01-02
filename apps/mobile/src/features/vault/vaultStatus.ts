import type { SymbolName } from "@/components/ui/Symbol"
import type { ServerVault } from "@/features/vault/serverVaults"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"
import type { MobileVaultAccess } from "@/features/vault/vaultAccess"
import { CLOUD_SERVER_LABEL, getSyncServerLabel } from "@/sync/serverConfig"
import type { VaultListItem } from "@/vault/addVault"

export interface VaultStatusLine {
	label: string
	icon: SymbolName
}

function capitalize(value: string): string {
	return value ? value[0]?.toUpperCase() + value.slice(1) : value
}

export function vaultServerLabel(item: VaultListItem): string {
	return item.syncConfig ? getSyncServerLabel(item.syncConfig) : CLOUD_SERVER_LABEL
}

export function localVaultStatus(
	item: VaultListItem,
	remote: ServerVault | null,
	access?: MobileVaultAccess,
): VaultStatusLine {
	if (access === "needsAccess") return { icon: { name: "lock", sf: "lock" }, label: "Needs access" }
	const server = vaultServerLabel(item)
	switch (item.status) {
		case "synced": {
			const remoteName = remote?.name ?? item.entry.name
			const target = remoteName !== item.entry.name ? `“${remoteName}” on ${server}` : server
			return {
				icon: { name: "cloud-check", sf: "checkmark.icloud" },
				label: `Syncs with ${target}`,
			}
		}
		case "paused":
			return {
				icon: { name: "circle-slash", sf: "pause.circle" },
				label: `Sync paused · ${server}`,
			}
		case "missing":
			return {
				icon: { name: "triangle-warning", sf: "exclamationmark.triangle" },
				label: "Folder not found",
			}
		default:
			return { icon: { name: "mobile", sf: "iphone" }, label: `Only on this ${DEVICE_LABEL}` }
	}
}

/** A vault whose key is lost would only fail to sync. */
export function canLinkVault(vault: ServerVault): boolean {
	return vault.access !== "lost"
}

export function describeServerVault(vault: ServerVault): string {
	if (vault.access === "lost") return "Nobody can open it any more"
	const members = vault.memberCount ?? 1
	const people = members === 1 ? "only you" : `${members} members`
	const role = vault.role === "owner" ? "Yours" : `Shared with you · ${capitalize(vault.role)}`
	const waiting = vault.access === "waiting" ? " · Waiting for its key" : ""
	return `${role} · ${people}${waiting}`
}

export function remoteVaultStatus(vault: ServerVault, server: string): VaultStatusLine {
	return {
		icon: { name: "download", sf: "icloud.and.arrow.down" },
		label: `${server} · ${describeServerVault(vault)}`,
	}
}
