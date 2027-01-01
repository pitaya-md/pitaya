import type { Platform } from "@pitaya/platform"
import * as endpoints from "@pitaya/sync-api"

import { activeServerUrl } from "./activeServer"
import { askCore, hasCore } from "./core"
import { getServerDeviceId, sessionTokens } from "./session"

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
	getPeople: (vaultId) => askCore((core) => core.vaultPeople(activeServerUrl(), vaultId)),
	setRole: (vaultId, userId, role) =>
		askCore((core) => core.setMemberRole(activeServerUrl(), vaultId, userId, role)),
	remove: (vaultId, userId) =>
		askCore((core) => core.removeMember(activeServerUrl(), vaultId, userId)),
	createGroup: (vaultId, name) =>
		askCore((core) => core.createGroup(activeServerUrl(), vaultId, name)),
	deleteGroup: (vaultId, groupId) =>
		askCore((core) => core.deleteGroup(activeServerUrl(), vaultId, groupId)),
	cancelInvite: (vaultId, inviteId) =>
		askCore((core) => core.cancelInvite(activeServerUrl(), vaultId, inviteId)),
} satisfies Platform["members"]
