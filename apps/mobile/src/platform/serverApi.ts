import type { Platform } from "@pitaya/platform"
import * as endpoints from "@pitaya/sync-api"
import { configureSyncRuntime } from "@pitaya/sync-engine"

import { activeServerUrl } from "./activeServer"
import { askCore, hasCore } from "./core"
import { getServerDeviceId, sessionTokens } from "./session"
import { mobileSyncRuntime } from "./syncRuntime"

configureSyncRuntime(mobileSyncRuntime)

export async function serverClient(serverUrl = activeServerUrl()): Promise<endpoints.ApiClient> {
	return new endpoints.ApiClient(serverUrl, {
		deviceId: await getServerDeviceId(serverUrl),
		tokens: sessionTokens,
	})
}

export const accountApi = {
	getUser: async (serverUrl) => (hasCore ? await askCore((core) => core.account(serverUrl)) : null),
	getCapabilities: async (serverUrl) =>
		await endpoints.getServerCapabilities(new endpoints.ApiClient(serverUrl, {})),
} satisfies Platform["account"]

export const devicesApi = {
	list: async () => await endpoints.listDevices(await serverClient()),
} satisfies Platform["devices"]

export const subscriptionApi = {
	getStatus: async (serverUrl) =>
		await endpoints.getSubscriptionStatus(await serverClient(serverUrl)),
} satisfies Platform["subscription"]

export const membersApi = {
	listMembers: async (vaultId) => await endpoints.listMembers(await serverClient(), vaultId),
	getVaultOverview: async (vaultId) =>
		await endpoints.getVaultOverview(await serverClient(), vaultId),
	listGroups: async (vaultId) => await endpoints.listGroups(await serverClient(), vaultId),
	createGroup: async (vaultId, name, memberIds) =>
		await endpoints.createGroup(await serverClient(), vaultId, name, memberIds),
	updateGroup: async (vaultId, groupId, update) =>
		await endpoints.updateGroup(await serverClient(), vaultId, groupId, update),
	deleteGroup: async (vaultId, groupId) =>
		await endpoints.deleteGroup(await serverClient(), vaultId, groupId),
	listAccessRules: async (vaultId) =>
		await endpoints.listAccessRules(await serverClient(), vaultId),
	setAccessRule: async (vaultId, rule) =>
		await endpoints.setAccessRule(await serverClient(), vaultId, rule),
	updateMemberRole: async (vaultId, userId, role) =>
		await endpoints.updateMemberRole(await serverClient(), vaultId, userId, role),
	removeMember: async (vaultId, userId) =>
		await endpoints.removeMember(await serverClient(), vaultId, userId),
	listInvites: async (vaultId) => await endpoints.listInvites(await serverClient(), vaultId),
	deleteInvite: async (vaultId, inviteId) =>
		await endpoints.deleteInvite(await serverClient(), vaultId, inviteId),
} satisfies Platform["members"]
