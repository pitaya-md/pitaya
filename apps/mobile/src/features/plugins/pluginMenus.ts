import { executeCommand } from "@pitaya/commands"
import { useVaultStore } from "@pitaya/core"
import { toVaultRelativePath } from "@pitaya/platform/utils"
import type { ContextMenuLocation } from "@pitaya.md/api"
import { useMemo } from "react"

import { usePlugins } from "@/features/plugins/pluginsStore"
import type { VaultPlugin } from "../../../modules/pitaya-core"

export interface PluginAction {
	key: string
	label: string
	run: () => void
}

/** What plugins add to the menu of a file or of the editor. */
export function pluginActions(
	plugins: readonly VaultPlugin[],
	location: ContextMenuLocation,
	path: string | null,
): PluginAction[] {
	const vaultPath = useVaultStore.getState().vault?.path
	const filePath = path && vaultPath ? toVaultRelativePath(path, vaultPath) : null
	return plugins.flatMap(({ contributed, manifest }) =>
		(contributed?.contextMenuItems ?? [])
			.filter((item) => item.location === location)
			.map(({ command, id, label }) => ({
				key: `${manifest.id}:${id}`,
				label,
				run: () =>
					executeCommand(`${manifest.id}:${command}`, {
						payload: { filePath, location },
						source: "menu",
					}),
			})),
	)
}

/** The items of the status bar. A phone has none, so they are in the menu of the note. */
export function usePluginStatusItems() {
	const plugins = usePlugins((store) => store.plugins)
	return useMemo(
		() =>
			plugins.flatMap(({ manifest, statusItems }) =>
				statusItems.map(({ command, id, text, tooltip }) => ({
					key: `${manifest.id}:${id}`,
					label: text ?? tooltip ?? id,
					onPress: command
						? () => void executeCommand(`${manifest.id}:${command}`, { source: "menu" })
						: undefined,
				})),
			),
		[plugins],
	)
}
