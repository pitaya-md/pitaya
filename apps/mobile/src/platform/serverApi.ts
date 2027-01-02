
import { activeServerUrl } from "./activeServer"
import { askCore, hasCore } from "./core"
import type { Platform } from "./index"

export const accountApi = {
	getUser: async (serverUrl) => (hasCore ? await askCore((core) => core.account(serverUrl)) : null),
} satisfies Platform["account"]

export const devicesApi = {
	list: () => askCore((core) => core.devices(activeServerUrl())),
} satisfies Platform["devices"]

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
