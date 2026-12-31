import { resolveSyncServerUrl, useRemoteVaultStore, useSubscriptionStore } from "@pitaya/core"
import type { InvitePreview } from "@pitaya/platform"
import { removeMember, previewInvite as requestInvitePreview } from "@pitaya/sync-api"
import { useEffect, useSyncExternalStore } from "react"
import { getAccountState, useAccount } from "@/features/account/account"
import { getAccountServer, isCloudServer } from "@/features/account/accountServer"
import { askCore, CoreProblem } from "@/platform/core"
import { serverClient } from "@/platform/serverApi"
import type { InviteRole, Protection, ServerVault, VaultAccess } from "../../../modules/pitaya-core"

export type { InviteRole, Protection, ServerVault, VaultAccess }

export interface ServerVaults {
	vaults: ServerVault[]
	isLoading: boolean
	problem: CoreProblem | null
}

const NOTHING: ServerVaults = { isLoading: false, problem: null, vaults: [] }

const listeners = new Set<() => void>()
const byServer = new Map<string, ServerVaults>()
const lastLoads = new Map<string, number>()
let loadCount = 0

function setVaults(server: string, next: Partial<ServerVaults>): void {
	byServer.set(server, { ...(byServer.get(server) ?? NOTHING), ...next })
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export async function refreshServerVaults(server = getAccountServer()): Promise<void> {
	const load = ++loadCount
	lastLoads.set(server, load)
	const finish = (next: Partial<ServerVaults>) => {
		if (lastLoads.get(server) === load) setVaults(server, { ...next, isLoading: false })
	}
	setVaults(server, { isLoading: true })
	try {
		const vaults = await askCore(async (core) =>
			(await core.account(server)) ? await core.vaults(server) : [],
		)
		finish({ problem: null, vaults })
	} catch (error) {
		const problem = error as CoreProblem
		finish(problem.kind === "signedOut" ? { problem, vaults: [] } : { problem })
	}
}

export function useServerVaults(server?: string): ServerVaults & { refresh: () => Promise<void> } {
	const { account, isAvailable, server: accountServer } = useAccount()
	const address = server ?? accountServer
	const vaults = useSyncExternalStore(subscribe, () => byServer.get(address) ?? NOTHING)
	const session = `${account?.userId ?? ""}:${account?.hasKeys ?? false}`
	useEffect(() => {
		if (isAvailable && session) void refreshServerVaults(address)
	}, [address, isAvailable, session])
	return { ...vaults, refresh: () => refreshServerVaults(address) }
}

/** The vaults of the server that the open vault syncs with, which can be another than the account's. */
export function useLinkedServerVaults(): ServerVaults {
	return useServerVaults(useRemoteVaultStore((state) => resolveSyncServerUrl(state.syncConfig)))
}

let pendingVault: { id: string; request: string } | null = null

/** Asks twice with the same call after a lost answer without making a second vault. */
async function createServerVault(vault: {
	name: string
	protection: Protection
}): Promise<ServerVault> {
	const server = getAccountServer()
	if (isCloudServer(server)) {
		await useSubscriptionStore.getState().ensureCloudEntitlement(server)
	}
	const request = JSON.stringify([server, vault.name, vault.protection])
	if (pendingVault?.request !== request) pendingVault = { id: crypto.randomUUID(), request }
	const { id } = pendingVault
	const created = await askCore((core) =>
		core.createVault(server, id, vault.name, vault.protection),
	)
	pendingVault = null
	void refreshServerVaults(server)
	return created
}

function vaultAccess(vaultId: string): Promise<VaultAccess> {
	return askCore((core) => core.vaultAccess(getAccountServer(), vaultId))
}

/** The vault once this device can use it, or `null` when it needs `unlockKeys` first. */
export async function openServerVault(vault: ServerVault): Promise<ServerVault | null> {
	const access = await vaultAccess(vault.id)
	if (access === "locked") return null
	if (access === "lost") {
		throw new Error(`Nobody can open “${vault.name}” any more, because its key is lost.`)
	}
	return { ...vault, access }
}

/** The same for a vault that does not exist yet. */
export async function openNewServerVault(vault: {
	name: string
	protection: Protection
}): Promise<ServerVault | null> {
	try {
		return await createServerVault(vault)
	} catch (error) {
		if (error instanceof CoreProblem && error.kind === "keysLocked") return null
		throw error
	}
}

/** Only the owner. It deletes the files and their history for every member. */
export async function deleteServerVault(vaultId: string): Promise<void> {
	const server = getAccountServer()
	await askCore((core) => core.deleteVault(server, vaultId))
	await refreshServerVaults(server)
}

export async function leaveServerVault(vaultId: string): Promise<void> {
	const { account, server } = getAccountState()
	if (!account) throw new Error("Sign in to leave this vault.")
	await removeMember(await serverClient(server), vaultId, account.userId)
	await refreshServerVaults(server)
}

let pendingInvite: { id: string; request: string } | null = null

/** Returns the link to send. It opens the vault, so it goes into no log. */
export async function inviteToVault(
	server: string,
	vaultId: string,
	email: string,
	role: InviteRole,
	note: string | null = null,
): Promise<string | null> {
	const request = JSON.stringify([server, vaultId, email, role, note])
	if (pendingInvite?.request !== request) pendingInvite = { id: crypto.randomUUID(), request }
	const { id } = pendingInvite
	const link = await askCore((core) => core.invite(server, vaultId, id, email, role, note))
	pendingInvite = null
	return link
}

export async function previewInvite(token: string): Promise<InvitePreview> {
	return await requestInvitePreview(await serverClient(getAccountServer()), token)
}

export async function acceptInvite(token: string, key: string | null): Promise<ServerVault> {
	const server = getAccountServer()
	const vault = await askCore((core) => core.acceptInvite(server, token, key))
	void refreshServerVaults(server)
	return vault
}
