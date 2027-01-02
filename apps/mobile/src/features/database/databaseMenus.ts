import { Alert } from "react-native"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"
import { DATABASE_VIEW_OPTIONS } from "@/features/database/databaseFormat"
import { openNewDatabase } from "@/features/database/databaseNavigation"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { presentSheet } from "@/features/navigation/routes"
import type { DatabaseRowTemplate, DatabaseViewKind } from "@/platform/databases"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getParentPath } from "@/utils/paths"

const VIEW_ICONS: Record<DatabaseViewKind, SymbolName> = {
	board: { name: "kanban", sf: "rectangle.split.3x1" },
	calendar: { name: "calendar", sf: "calendar" },
	gallery: { name: "grid", sf: "square.grid.2x2" },
	table: { name: "table", sf: "tablecells" },
}

function templateIcon(template: DatabaseRowTemplate): MenuItem["icon"] {
	if (/bug/iu.test(template.id)) return { name: "bug", sf: "ladybug" }
	return { name: "file-text", sf: "doc.text" }
}

export function buildNewRowGroups(
	templates: DatabaseRowTemplate[],
	create: (template: string | null) => void,
): MenuGroup[] {
	const blank: MenuItem = {
		icon: { name: "pencil-line", sf: "square.and.pencil" },
		key: "new-note",
		label: "New note",
		onPress: () => create(null),
	}
	if (templates.length === 0) return [[blank]]
	return [
		[blank],
		templates.map((template) => ({
			icon: templateIcon(template),
			key: `template-${template.id}`,
			label: template.name,
			onPress: () => create(template.id),
			subtitle: template.headings || undefined,
		})),
	]
}

function confirmDeleteView(name: string, onConfirm: () => void): void {
	Alert.alert(`Delete “${name}”?`, "The notes in this database are not affected.", [
		{ style: "cancel", text: "Cancel" },
		{ onPress: onConfirm, style: "destructive", text: "Delete view" },
	])
}

function activeViewGroup(
	database: OpenDatabase,
	onRename: () => void,
): MenuGroup {
	const { view, views } = database.page
	return [
		{
			icon: { name: "pencil", sf: "pencil" },
			key: "rename-view",
			label: `Rename “${view.name}”`,
			onPress: onRename,
		},
		{
			icon: { name: "copy", sf: "plus.square.on.square" },
			key: "duplicate-view",
			label: "Duplicate view",
			onPress: database.duplicateView,
		},
		{
			destructive: true,
			disabled: views.length <= 1,
			icon: { name: "trash", sf: "trash" },
			key: "delete-view",
			label: "Delete view",
			onPress: () => confirmDeleteView(view.name, database.removeView),
		},
	]
}

export function buildDatabaseMoreGroups(
	database: OpenDatabase,
	onRenameView: () => void,
): MenuGroup[] {
	const { folderPath } = database
	return [
		DATABASE_VIEW_OPTIONS.map((option) => ({
			icon: VIEW_ICONS[option.value],
			key: `new-${option.value}`,
			label: `New ${option.label.toLowerCase()} view`,
			onPress: () => {
				triggerSelectionHaptic()
				database.addView(option.value)
			},
		})),
		activeViewGroup(database, onRenameView),
		[
			{
				icon: { name: "external-link", sf: "square.and.arrow.up" },
				key: "share-template",
				label: "Share as template…",
				onPress: () => presentSheet("share-template", { folderPath }),
			},
			{
				icon: { name: "plus", sf: "plus.rectangle.on.rectangle" },
				key: "new-database",
				label: "New database",
				onPress: () => openNewDatabase({ parentPath: getParentPath(folderPath) }),
			},
		],
	]
}
