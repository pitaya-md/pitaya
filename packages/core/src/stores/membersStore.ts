import type {
	AccessRule,
	GroupUpdate,
	MemberDevice,
	RemoteVaultInfo,
	VaultGroup,
	VaultInvite,
	VaultMember,
	VaultPresencePeer,
} from "@pitaya/platform"
import { getPlatform } from "@pitaya/platform"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"
import { requiresCloudEntitlement, resolveSyncServerUrl } from "../sync/serverConfig"
import { useAccessStore } from "./accessStore"
import { useRemoteVaultStore } from "./remoteVaultStore"
import { useSubscriptionStore } from "./subscriptionStore"

export interface MembersState {
	members: VaultMember[]
	memberCache: Record<string, VaultMember[]>
	activeMemberCacheKey: string | null
	invites: VaultInvite[]
	groups: VaultGroup[]
	accessRules: AccessRule[]
	presence: VaultPresencePeer[]
	memberDevices: MemberDevice[]
	overviewVault: RemoteVaultInfo | null
	overviewVaultId: string | null
	myRole: string | null
	loading: boolean
	error: string | null

	fetchOverview: (vaultId: string) => Promise<void>
	createGroup: (vaultId: string, name: string, memberIds: string[]) => Promise<VaultGroup>
	updateGroup: (vaultId: string, groupId: string, update: GroupUpdate) => Promise<VaultGroup>
	deleteGroup: (vaultId: string, groupId: string) => Promise<void>
	setAccessRule: (vaultId: string, rule: AccessRule) => Promise<AccessRule | null>

	fetchMembers: (vaultId: string, serverUrl?: string) => Promise<void>
	ensureMembers: (vaultId: string, serverUrl?: string) => Promise<VaultMember[]>
	updateMemberRole: (vaultId: string, userId: string, role: string) => Promise<void>
	removeMember: (vaultId: string, userId: string) => Promise<void>
	fetchInvites: (vaultId: string) => Promise<void>
	deleteInvite: (vaultId: string, inviteId: string) => Promise<void>
	clearError: () => void
}

const memberLoads = new Map<string, Promise<VaultMember[]>>()

function resolveServerUrl(serverUrl?: string): string {
	if (serverUrl) return serverUrl.trim().replace(/\/+$/, "")
	return resolveSyncServerUrl(useRemoteVaultStore.getState().syncConfig)
}

async function ensureMemberMutationAllowed(): Promise<void> {
	const syncConfig = useRemoteVaultStore.getState().syncConfig
	if (!requiresCloudEntitlement(syncConfig)) return
	await useSubscriptionStore.getState().ensureCloudEntitlement(resolveSyncServerUrl(syncConfig))
}

export const useMembersStore = create<MembersState>()(
	devtools(
		immer((set, get) => {
			const loadMembers = async (
				vaultId: string,
				serverUrl: string | undefined,
				force: boolean,
			): Promise<VaultMember[]> => {
				const resolvedServerUrl = resolveServerUrl(serverUrl)
				const cacheKey = `${resolvedServerUrl}:${vaultId}`
				const cached = get().memberCache[cacheKey]
				if (!force && cached) {
					set((state) => {
						state.members = cached
						state.activeMemberCacheKey = cacheKey
					})
					return cached
				}

				const existingLoad = memberLoads.get(cacheKey)
				if (existingLoad) return existingLoad

				set((state) => {
					state.loading = true
					state.error = null
					if (state.activeMemberCacheKey !== cacheKey) {
						state.members = []
						state.activeMemberCacheKey = cacheKey
					}
				})

				const load = (async () => {
					const platform = getPlatform()
					const members = await platform.members.listMembers(vaultId)
					set((state) => {
						state.members = members
						state.memberCache[cacheKey] = members
						state.activeMemberCacheKey = cacheKey
						state.loading = false
					})
					return members
				})()
					.catch((error) => {
						const message = String(error)
						set((state) => {
							state.loading = false
							if (!message.includes("403")) {
								state.error = message
							}
						})
						return []
					})
					.finally(() => memberLoads.delete(cacheKey))

				memberLoads.set(cacheKey, load)
				return load
			}

			return {
				members: [],
				memberCache: {},
				activeMemberCacheKey: null,
				invites: [],
				groups: [],
				accessRules: [],
				presence: [],
				memberDevices: [],
				overviewVault: null,
				overviewVaultId: null,
				myRole: null,
				loading: false,
				error: null,

				fetchOverview: async (vaultId) => {
					const resolvedServerUrl = resolveServerUrl()
					const cacheKey = `${resolvedServerUrl}:${vaultId}`
					set((state) => {
						state.loading = true
						state.error = null
						if (state.activeMemberCacheKey !== cacheKey) {
							state.members = []
							state.invites = []
							state.groups = []
							state.accessRules = []
							state.presence = []
							state.myRole = null
							state.activeMemberCacheKey = cacheKey
						}
					})
					try {
						const overview = await getPlatform().members.getVaultOverview(vaultId)
						set((state) => {
							state.members = overview.members
							state.memberCache[cacheKey] = overview.members
							state.invites = overview.invites
							state.groups = overview.groups
							state.accessRules = overview.accessRules
							state.presence = overview.presence
							state.memberDevices = overview.devices
							state.overviewVault = overview.vault
							state.overviewVaultId = vaultId
							state.myRole = overview.myRole
							state.loading = false
						})
					} catch (e) {
						set((state) => {
							state.loading = false
							state.error = String(e)
						})
					}
				},

				createGroup: async (vaultId, name, memberIds) => {
					try {
						await ensureMemberMutationAllowed()
						const group = await getPlatform().members.createGroup(vaultId, name, memberIds)
						set((state) => {
							state.groups.push(group)
						})
						return group
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
						throw e
					}
				},

				updateGroup: async (vaultId, groupId, update) => {
					try {
						await ensureMemberMutationAllowed()
						const group = await getPlatform().members.updateGroup(vaultId, groupId, update)
						set((state) => {
							const index = state.groups.findIndex((candidate) => candidate.id === groupId)
							if (index === -1) state.groups.push(group)
							else state.groups[index] = group
						})
						return group
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
						throw e
					}
				},

				deleteGroup: async (vaultId, groupId) => {
					try {
						await ensureMemberMutationAllowed()
						await getPlatform().members.deleteGroup(vaultId, groupId)
						set((state) => {
							state.groups = state.groups.filter((group) => group.id !== groupId)
							for (const rule of state.accessRules) {
								rule.entries = rule.entries.filter(
									(entry) => entry.principalType !== "group" || entry.principalId !== groupId,
								)
							}
						})
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
						throw e
					}
				},

				setAccessRule: async (vaultId, rule) => {
					try {
						await ensureMemberMutationAllowed()
						const saved = await getPlatform().members.setAccessRule(vaultId, rule)
						set((state) => {
							const remaining = state.accessRules.filter(
								(candidate) => candidate.path !== rule.path,
							)
							state.accessRules = saved ? [...remaining, saved] : remaining
						})
						return saved
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
						throw e
					}
				},

				fetchMembers: async (vaultId, serverUrl) => {
					await loadMembers(vaultId, serverUrl, true)
				},

				ensureMembers: (vaultId, serverUrl) => loadMembers(vaultId, serverUrl, false),

				updateMemberRole: async (vaultId, userId, role) => {
					try {
						const platform = getPlatform()
						await ensureMemberMutationAllowed()
						await platform.members.updateMemberRole(vaultId, userId, role)
						set((state) => {
							const member = state.members.find((m) => m.userId === userId)
							if (member) member.role = role
							if (state.activeMemberCacheKey) {
								const cachedMember = state.memberCache[state.activeMemberCacheKey]?.find(
									(candidate) => candidate.userId === userId,
								)
								if (cachedMember) cachedMember.role = role
							}
						})
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
					}
				},

				removeMember: async (vaultId, userId) => {
					try {
						const platform = getPlatform()
						await ensureMemberMutationAllowed()
						await platform.members.removeMember(vaultId, userId)
						set((state) => {
							state.members = state.members.filter((m) => m.userId !== userId)
							for (const group of state.groups) {
								group.memberIds = group.memberIds.filter((memberId) => memberId !== userId)
							}
							for (const rule of state.accessRules) {
								rule.entries = rule.entries.filter(
									(entry) => entry.principalType !== "user" || entry.principalId !== userId,
								)
							}
							if (state.activeMemberCacheKey) {
								state.memberCache[state.activeMemberCacheKey] = state.memberCache[
									state.activeMemberCacheKey
								].filter((member) => member.userId !== userId)
							}
						})
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
					}
				},

				fetchInvites: async (vaultId) => {
					try {
						const platform = getPlatform()
						const invites = await platform.members.listInvites(vaultId)
						set((state) => {
							state.invites = invites
						})
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
					}
				},

				deleteInvite: async (vaultId, inviteId) => {
					try {
						const platform = getPlatform()
						await ensureMemberMutationAllowed()
						await platform.members.deleteInvite(vaultId, inviteId)
						set((state) => {
							state.invites = state.invites.filter((i) => i.id !== inviteId)
						})
					} catch (e) {
						set((state) => {
							state.error = String(e)
						})
					}
				},

				clearError: () =>
					set((state) => {
						state.error = null
					}),
			}
		}),
		{ name: "membersStore" },
	),
)

useAccessStore.subscribe((state, previous) => {
	if (state.access === previous.access || !state.access) return
	const { overviewVaultId, fetchOverview } = useMembersStore.getState()
	if (overviewVaultId) void fetchOverview(overviewVaultId)
})
