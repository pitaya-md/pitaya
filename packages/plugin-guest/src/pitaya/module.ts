import { definePlugin, PLUGIN_PERMISSIONS } from "@pitaya.md/api"
import { partialModule } from "../missing"

export function createPitayaModule(): object {
	return partialModule("@pitaya.md/api", { definePlugin, PLUGIN_PERMISSIONS })
}
