import { getParentPath } from "@pitaya/core"
import type { DatabaseView, DatabaseViewType } from "@pitaya/properties/database"
import { Alert } from "react-native"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"
import type { DatabaseRowTemplateChoice } from "@/features/database/databaseAdapter"
import { DATABASE_VIEW_OPTIONS } from "@/features/database/databaseFormat"
import { openNewDatabase } from "@/features/database/databaseNavigation"
import type { DatabaseViewModel } from "@/features/database/useDatabaseView"
import { presentSheet } from "@/features/navigation/routes"
import { triggerSelectionHaptic } from "@/utils/haptics"

const VIEW_ICONS: Record<DatabaseViewType, SymbolName> = {
	board: { name: "kanban", sf: "rectangle.split.3x1" },
	calendar: { name: "calendar", sf: "calendar" },
	gallery: { name: "grid", sf: "square.grid.2x2" },
	table: { name: "table", sf: "tablecells" },
}

function templateIcon(template: DatabaseRowTemplateChoice): MenuItem["icon"] {
	if (/bug/iu.test(template.id)) return { name: "bug", sf: "ladybug" }
	return { name: "file-text", sf: "doc.text" }
}

export function buildNewRowGroups(
	templates: DatabaseRowTemplateChoice[],
	create: (template?: DatabaseRowTemplateChoice) => void,
): MenuGroup[] {
	const blank: MenuItem = {
		icon: { name: "pencil-line", sf: "square.and.pencil" },
		key: "new-note",
		label: "New note",
		onPress: () => create(),
	}
	if (templates.length === 0) return [[blank]]
	return [
		[blank],
		templates.map((template) => ({
			icon: templateIcon(template),
			key: `template-${template.id}`,
			label: template.name,
			onPress: () => create(template),
			subtitle: template.subtitle || undefined,
		})),
	]
}

function confirmDeleteView(view: DatabaseView, onConfirm: () => void): void {
	Alert.alert(`Delete “${view.name}”?`, "The notes in this database are not affected.", [
		{ style: "cancel", text: "Cancel" },
		{ onPress: onConfirm, style: "destructive", text: "Delete view" },
	])
}

function activeViewGroup(
	model: DatabaseViewModel,
	view: DatabaseView,
	onRename: () => void,
): MenuGroup {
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
			onPress: () => model.duplicateView(view),
		},
		{
			destructive: true,
			disabled: (model.config?.views.length ?? 0) <= 1,
			icon: { name: "trash", sf: "trash" },
			key: "delete-view",
			label: "Delete view",
			onPress: () => confirmDeleteView(view, () => model.removeView(view)),
		},
	]
}

export function buildDatabaseMoreGroups(
	model: DatabaseViewModel,
	onRenameView: () => void,
): MenuGroup[] {
	const { activeView, folderPath } = model
	return [
		...(activeView
			? [
					DATABASE_VIEW_OPTIONS.map((option) => ({
						icon: VIEW_ICONS[option.value],
						key: `new-${option.value}`,
						label: `New ${option.label.toLowerCase()} view`,
						onPress: () => {
							triggerSelectionHaptic()
							model.addView(option.value)
						},
					})),
					activeViewGroup(model, activeView, onRenameView),
				]
			: []),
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
