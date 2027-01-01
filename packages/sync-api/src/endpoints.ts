import type { ServerCapabilities } from "@pitaya/platform"
import type { ApiClient } from "./client"
import { mapCapabilities } from "./mappers"

export async function getServerCapabilities(api: ApiClient): Promise<ServerCapabilities> {
	return mapCapabilities(await api.json<unknown>("GET", "/meta/v1/capabilities", "Capabilities"))
}
