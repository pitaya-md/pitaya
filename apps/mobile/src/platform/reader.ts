import { useAuthStore } from "@/stores/authStore"
import { useDevicesStore } from "@/stores/devicesStore"
import { useMembersStore } from "@/stores/membersStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"

import { deviceApi } from "./device"
import { toLocalDate } from "./tasks"

interface Named {
	id: string
	label: string
}

/** Who reads on this phone, and the names of everyone that a note can name. */
export interface Reader {
	today: string
	timeZone: string
	locale: string
	user: string | null
	device: string
	members: Named[]
	devices: Named[]
}

let devicesLoad: Promise<void> | null = null

/** The signed-in person of a vault that syncs. */
function signedInUser(): string | null {
	const { authenticated, user } = useAuthStore.getState()
	const isLinked = useRemoteVaultStore.getState().syncConfig.remoteVaultId !== null
	return authenticated && isLinked ? (user?.userId ?? null) : null
}

async function loadPeople(): Promise<Pick<Reader, "devices" | "members">> {
	const vaultId = useRemoteVaultStore.getState().syncConfig.remoteVaultId
	if (!vaultId || !useAuthStore.getState().authenticated) return { devices: [], members: [] }
	devicesLoad ??= useDevicesStore.getState().fetchDevices()
	await Promise.all([useMembersStore.getState().ensurePeople(vaultId), devicesLoad])
	return {
		devices: useDevicesStore.getState().deviceEntries.map(({ id, name }) => ({ id, label: name })),
		members: useMembersStore.getState().members.map(({ displayName, email, userId }) => ({
			id: userId,
			label: displayName || email,
		})),
	}
}

export async function describeReader(): Promise<Reader> {
	const [device, people] = await Promise.all([deviceApi.getDeviceId(), loadPeople()])
	const { locale, timeZone } = Intl.DateTimeFormat().resolvedOptions()
	return {
		...people,
		device,
		locale,
		timeZone,
		today: toLocalDate(new Date()),
		user: signedInUser(),
	}
}

/** How a note names who edits on this phone. */
export async function currentAuthor(): Promise<string> {
	return signedInUser() ?? `device:${await deviceApi.getDeviceId()}`
}
