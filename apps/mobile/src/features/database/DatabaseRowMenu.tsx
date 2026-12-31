import { getBaseName, getErrorMessage, saveDatabaseRowTemplate, updateDatabaseCell } from "@pitaya/core"
import { getPropertyValueList, getSortedPropertyOptions } from "@pitaya/properties"
import type { DatabaseRow } from "@pitaya/properties/database"
import type { Href } from "expo-router"

import type { MenuGroup } from "@/components/ui/menuTypes"
import type { DatabaseViewModel } from "@/features/database/useDatabaseView"
import { toast } from "@/features/feedback/useToast"
import { EntryContextMenu } from "@/features/file-explorer/EntryContextMenu"
import type { EntryContextMenuProps } from "@/features/file-explorer/entryContextMenuTypes"
import { useEntryMenuGroups } from "@/features/file-explorer/useEntryMenuGroups"
import { openNote } from "@/features/navigation/routes"
import { triggerSelectionHaptic } from "@/utils/haptics"

function statusGroup(model: DatabaseViewModel, row: DatabaseRow): MenuGroup {
	const { statusKey } = model.roles
	const definition = statusKey ? model.resolved.byKey.get(statusKey) : undefined
	if (!definition) return []
	const current = getPropertyValueList(row.meta[definition.key]).map(String)
	return getSortedPropertyOptions(definition).map((option) => ({
		checked: current.includes(option.id),
		key: `status-${option.id}`,
		label: option.label,
		onPress: () => {
			triggerSelectionHaptic()
			const value = definition.multiple ? [option.id] : option.id
			updateDatabaseCell(model.folderPath, row.path, definition.key, value).catch(
				(error: unknown) => toast(getErrorMessage(error)),
			)
		},
	}))
}

function saveAsTemplate(folderPath: string, row: DatabaseRow): void {
	saveDatabaseRowTemplate(folderPath, row.path, row.title).then(
		() => toast(`Saved “${row.title}” as a template`),
		(error: unknown) => toast(getErrorMessage(error)),
	)
}

/** A row is a note: a tap opens it, and holding it changes the status or the file. */
export function DatabaseRowMenu({
	children,
	model,
	row,
}: {
	children: EntryContextMenuProps["children"]
	model: DatabaseViewModel
	row: DatabaseRow
}) {
	const entryGroups = useEntryMenuGroups()
	const groups: MenuGroup[] = [
		statusGroup(model, row),
		[
			{
				icon: { name: "file-plus", sf: "doc.badge.plus" },
				key: "template",
				label: "Save as row template",
				onPress: () => saveAsTemplate(model.folderPath, row),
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
