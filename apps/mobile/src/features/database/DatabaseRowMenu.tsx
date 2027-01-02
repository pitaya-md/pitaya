import type { Href } from "expo-router"

import type { MenuGroup } from "@/components/ui/menuTypes"
import { changeRowStatus, saveRowTemplate } from "@/features/database/databaseActions"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { toast } from "@/features/feedback/useToast"
import { EntryContextMenu } from "@/features/file-explorer/EntryContextMenu"
import type { EntryContextMenuProps } from "@/features/file-explorer/entryContextMenuTypes"
import { useEntryMenuGroups } from "@/features/file-explorer/useEntryMenuGroups"
import { openNote } from "@/features/navigation/routes"
import type { DatabasePage, DatabaseRow } from "@/platform/databases"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getBaseName } from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"

function statusGroup(status: DatabasePage["status"], row: DatabaseRow): MenuGroup {
	if (!status) return []
	return status.choices.map((option) => ({
		checked: option.id === row.status?.id,
		key: `status-${option.id}`,
		label: option.label,
		onPress: () => {
			triggerSelectionHaptic()
			void changeRowStatus(row, status, option.id)
		},
	}))
}

function saveAsTemplate(folderPath: string, row: DatabaseRow): void {
	saveRowTemplate(folderPath, row).then(
		() => toast(`Saved “${row.title}” as a template`),
		(error: unknown) => toast(getErrorMessage(error)),
	)
}

/** A row is a note: a tap opens it, and holding it changes the status or the file. */
export function DatabaseRowMenu({
	children,
	database,
	row,
}: {
	children: EntryContextMenuProps["children"]
	database: OpenDatabase
	row: DatabaseRow
}) {
	const entryGroups = useEntryMenuGroups()
	const groups: MenuGroup[] = [
		statusGroup(database.page.status, row),
		[
			{
				icon: { name: "file-plus", sf: "doc.badge.plus" },
				key: "template",
				label: "Save as row template",
				onPress: () => saveAsTemplate(database.folderPath, row),
			},
		],
		...entryGroups({ isDir: false, name: getBaseName(row.path), path: row.path }),
	]
	return (
		<EntryContextMenu
			groups={groups.filter((group) => group.length > 0)}
			header={row.title}
			href={{ params: { filePath: row.path }, pathname: "/note" } as Href}
			onPress={() => openNote(row.path, { reuseActive: true })}
		>
			{children}
		</EntryContextMenu>
	)
}
