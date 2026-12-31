import type { CurrentUser } from "@pitaya/platform"
import { getPlatform } from "@pitaya/platform"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { DEFAULT_SYNC_SERVER_URL, normalizeServerUrl } from "../sync/serverConfig"

/** The account on the server that the open vault syncs with. */
export interface AuthState {
	authenticated: boolean
	user: CurrentUser | null
	serverUrl: string

	checkAuth: (serverUrl: string) => Promise<CurrentUser | null>
}

let lastCheck = 0

export const useAuthStore = create<AuthState>()(
	devtools(
		(set) => ({
			authenticated: false,
			user: null,
			serverUrl: DEFAULT_SYNC_SERVER_URL,

			checkAuth: async (requestedServerUrl) => {
				const serverUrl = normalizeServerUrl(requestedServerUrl)
				const check = ++lastCheck
				const user = await getPlatform()
					.account.getUser(serverUrl)
					.catch((error: unknown) => {
						console.error("[Account could not be read]", error)
						return null
					})
				if (check === lastCheck) set({ authenticated: user !== null, serverUrl, user })
				return user
			},
		}),
		{ name: "authStore" },
	),
)
