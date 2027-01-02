import type { FileEntry } from "@pitaya/platform"

import type { MenuGroup } from "@/components/ui/menuTypes"
import { buildEntryMenuGroups } from "@/features/file-explorer/entryActions"
import { pluginActions } from "@/features/plugins/pluginMenus"
import { usePlugins } from "@/features/plugins/pluginsStore"

export function useEntryMenuGroups(onNavigate?: () => void): (entry: FileEntry) => MenuGroup[] {
	const plugins = usePlugins((store) => store.plugins)
	return (entry) =>
		buildEntryMenuGroups(entry, pluginActions(plugins, "file", entry.path), onNavigate)
}
