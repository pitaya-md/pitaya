import type { Platform } from "@pitaya/platform"
import * as Device from "expo-device"
import { Platform as ReactNativePlatform } from "react-native"

import { activeServerUrl } from "./activeServer"
import { getServerDeviceId } from "./session"

function getDeviceId(): Promise<string> {
	return getServerDeviceId(activeServerUrl())
}

function getDeviceTypeLabel(deviceType: Device.DeviceType | null): string {
	switch (deviceType) {
		case Device.DeviceType.PHONE:
			return "phone"
		case Device.DeviceType.TABLET:
			return "tablet"
		case Device.DeviceType.DESKTOP:
			return "desktop"
		case Device.DeviceType.TV:
			return "tv"
		default:
			return "unknown"
	}
}

async function getDeviceInfo() {
	const deviceType = await Device.getDeviceTypeAsync().catch(() => Device.deviceType)
	const deviceName =
		Device.deviceName ?? Device.modelName ?? Device.brand ?? `${ReactNativePlatform.OS} device`

	return {
		deviceId: await getDeviceId(),
		deviceName,
		deviceType: getDeviceTypeLabel(deviceType),
	}
}

export const deviceApi = {
	getDeviceId,
	getDeviceInfo,
} satisfies Platform["device"]
