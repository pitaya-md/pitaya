import type {
	GivenRole,
	VaultGroup,
	VaultInvite,
	VaultMember,
	VaultPeople,
	VaultPresence,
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
	/** The vault that the rest is about, also while it loads. */
	vaultId: string | null
	isLoaded: boolean
	members: VaultMember[]
	invites: VaultInvite[]
	groups: VaultGroup[]
	presence: VaultPresence[]
	error: string | null

	/** Never rejects. A failure is the `error`, and what was there stays. */
	fetchPeople: (vaultId: string) => Promise<void>
	/** Asks the server only when the people of this vault are not here yet. */
	ensurePeople: (vaultId: string) => Promise<void>
	createGroup: (vaultId: string, name: string) => Promise<void>
	deleteGroup: (vaultId: string, groupId: string) => Promise<void>
	setRole: (vaultId: string, userId: string, role: GivenRole) => Promise<void>
	removeMember: (vaultId: string, userId: string) => Promise<void>
	cancelInvite: (vaultId: string, inviteId: string) => Promise<void>
}

const NOBODY: VaultPeople = { members: [], groups: [], invites: [], presence: [] }

let lastLoad: { vaultId: string; done: Promise<void> } | null = null

async function ensureMemberMutationAllowed(): Promise<void> {
	const syncConfig = useRemoteVaultStore.getState().syncConfig
	if (!requiresCloudEntitlement(syncConfig)) return
	await useSubscriptionStore.getState().ensureCloudEntitlement(resolveSyncServerUrl(syncConfig))
}

export const useMembersStore = create<MembersState>()(
	devtools(
		immer((set, get) => {
			const load = async (vaultId: string): Promise<void> => {
				const isLast = () => lastLoad === current
				const ask = async () => {
					try {
						const people = await getPlatform().members.getPeople(vaultId)
						if (isLast()) set({ ...people, isLoaded: true })
					} catch (error) {
						if (isLast()) set({ error: String(error) })
					}
				}
				if (get().vaultId !== vaultId) set({ ...NOBODY, vaultId, isLoaded: false })
				set({ error: null })
				const current = { vaultId, done: Promise.resolve() }
				lastLoad = current
				current.done = ask()
				await current.done
				if (isLast()) lastLoad = null
			}

			return {
				...NOBODY,
				vaultId: null,
				isLoaded: false,
				error: null,

				fetchPeople: load,

				ensurePeople: async (vaultId) => {
					if (lastLoad?.vaultId === vaultId) return await lastLoad.done
					if (get().vaultId !== vaultId || !get().isLoaded) await load(vaultId)
				},

				createGroup: async (vaultId, name) => {
					await ensureMemberMutationAllowed()
					const group = await getPlatform().members.createGroup(vaultId, name)
					set((state) => {
						if (!state.groups.some(({ id }) => id === group.id)) state.groups.push(group)
					})
				},

				deleteGroup: async (vaultId, groupId) => {
					await ensureMemberMutationAllowed()
					await getPlatform().members.deleteGroup(vaultId, groupId)
					set((state) => {
						state.groups = state.groups.filter((group) => group.id !== groupId)
					})
				},

				setRole: async (vaultId, userId, role) => {
					await ensureMemberMutationAllowed()
					await getPlatform().members.setRole(vaultId, userId, role)
					set((state) => {
						const member = state.members.find((member) => member.userId === userId)
						if (member) member.role = role
					})
				},

				removeMember: async (vaultId, userId) => {
					await ensureMemberMutationAllowed()
					await getPlatform().members.remove(vaultId, userId)
					set((state) => {
						state.members = state.members.filter((member) => member.userId !== userId)
						for (const group of state.groups) {
							group.memberIds = group.memberIds.filter((memberId) => memberId !== userId)
						}
					})
				},

				cancelInvite: async (vaultId, inviteId) => {
					await ensureMemberMutationAllowed()
					await getPlatform().members.cancelInvite(vaultId, inviteId)
					set((state) => {
						state.invites = state.invites.filter((invite) => invite.id !== inviteId)
					})
				},
			}
		}),
		{ name: "membersStore" },
	),
)

useAccessStore.subscribe((state, previous) => {
	if (state.access === previous.access || !state.access) return
	const { vaultId, fetchPeople } = useMembersStore.getState()
	if (vaultId) void fetchPeople(vaultId)
})
