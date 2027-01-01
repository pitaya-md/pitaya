import type { AccountDevice } from "@pitaya/platform"
import { getPlatform } from "@pitaya/platform"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"

export interface DevicesState {
	deviceEntries: AccountDevice[]
	loading: boolean
	error: string | null

	fetchDevices: () => Promise<void>
}

export const useDevicesStore = create<DevicesState>()(
	devtools(
		immer((set) => ({
			deviceEntries: [],
			loading: false,
			error: null,

			fetchDevices: async () => {
				set((state) => {
					state.loading = true
					state.error = null
				})
				try {
					const platform = getPlatform()
					const devices = await platform.devices.list()
					set((state) => {
						state.deviceEntries = devices
						state.loading = false
					})
				} catch (e) {
					set((state) => {
						state.loading = false
						state.error = String(e)
					})
				}
			},
		})),
		{ name: "devicesStore" },
	),
)
