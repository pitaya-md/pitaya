import { Stack, useLocalSearchParams } from "expo-router"
import { useState } from "react"
import { ActivityIndicator, Platform, ScrollView, StyleSheet, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { FilterChip } from "@/components/ui/FilterChip"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { SearchBar } from "@/components/ui/SearchBar"
import { TextPromptDialog } from "@/components/ui/TextPromptDialog"
import { toolbarMenuGroups } from "@/components/ui/toolbarMenuGroups"
import { DatabaseBoardView } from "@/features/database/DatabaseBoardView"
import { DatabaseCalendarView } from "@/features/database/DatabaseCalendarView"
import { DatabaseFabMenu } from "@/features/database/DatabaseFabMenu"
import { DatabaseGalleryView } from "@/features/database/DatabaseGalleryView"
import { buildDatabaseMoreGroups, buildNewRowGroups } from "@/features/database/databaseMenus"
import { openDatabaseViewOptions, readParam } from "@/features/database/databaseNavigation"
import {
	type DatabaseCollectionProps,
	DatabaseTableView,
} from "@/features/database/DatabaseTableView"
import { DatabaseViewBar } from "@/features/database/DatabaseViewBar"
import { type OpenDatabase, useDatabase } from "@/features/database/useDatabase"
import { openNote } from "@/features/navigation/routes"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { DatabaseFilter } from "@/platform/databases"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getBaseName } from "@/utils/paths"

const IS_IOS = Platform.OS === "ios"

interface DatabaseHeaderProps {
	moreGroups: MenuGroup[]
	name: string
	newGroups: MenuGroup[]
	onOptions: () => void
}

function DatabaseHeaderIos({ moreGroups, name, newGroups, onOptions }: DatabaseHeaderProps) {
	return (
		<>
			<Stack.Toolbar placement="right">
				<Stack.Toolbar.Button
					accessibilityLabel="View options"
					icon="slider.horizontal.3"
					onPress={onOptions}
				/>
				<Stack.Toolbar.Menu accessibilityLabel="More" icon="ellipsis" title={name}>
					{toolbarMenuGroups(moreGroups)}
				</Stack.Toolbar.Menu>
			</Stack.Toolbar>
			<Stack.Toolbar placement="bottom">
				<Stack.Toolbar.SearchBarSlot />
				<Stack.Toolbar.Menu
					accessibilityLabel={`New note in ${name}`}
					icon="plus"
					separateBackground
					title="New"
					variant="prominent"
				>
					{toolbarMenuGroups(newGroups)}
				</Stack.Toolbar.Menu>
			</Stack.Toolbar>
		</>
	)
}

function DatabaseHeaderAndroid({
	moreGroups,
	onOptions,
}: Pick<DatabaseHeaderProps, "moreGroups" | "onOptions">) {
	return (
		<HeaderActions>
			<HeaderIconButton
				accessibilityLabel="View options"
				icon={{ name: "slider-3", sf: "slider.horizontal.3" }}
				onPress={onOptions}
			/>
			<NativeMenu
				accessibilityLabel="More"
				groups={moreGroups}
				icon={{ name: "more-horizontal", sf: "ellipsis" }}
			/>
		</HeaderActions>
	)
}

/** Without these a person cannot tell why some notes are missing. */
function ActiveFilters({ database }: { database: OpenDatabase }) {
	const filters = database.page.filters.filter((filter) => filter.isOn)
	if (filters.length === 0) return null
	const remove = (filter: DatabaseFilter) => {
		triggerSelectionHaptic()
		database.setFilter(filter, false)
	}
	return (
		<View accessibilityLabel="Active filters" style={styles.activeFilters}>
			{filters.map((filter) => (
				<FilterChip
					accessibilityLabel={`Remove filter ${filter.label}`}
					key={JSON.stringify(filter.filter)}
					label={filter.label}
					onRemove={() => remove(filter)}
					selected
				/>
			))}
		</View>
	)
}

function DatabaseCollection(props: DatabaseCollectionProps) {
	const { database, onCreate } = props
	switch (database.page.view.kind) {
		case "board":
			return <DatabaseBoardView database={database} onCreate={onCreate} />
		case "calendar":
			return <DatabaseCalendarView database={database} />
		case "gallery":
			return <DatabaseGalleryView database={database} />
		default:
			return <DatabaseTableView {...props} />
	}
}

export function DatabaseScreen() {
	useHideTabBar()
	const params = useLocalSearchParams<{
		folderPath?: string | string[]
		view?: string | string[]
	}>()
	const folderPath = readParam(params.folderPath) ?? ""
	const { colors } = useMobileColors()
	const [search, setSearch] = useState("")
	const [renaming, setRenaming] = useState(false)
	const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(() => new Set())
	const { page, ...actions } = useDatabase(folderPath, readParam(params.view), search)
	const database = page ? { ...actions, page } : null
	const name = getBaseName(folderPath)

	async function createRow(group: string | null, template: string | null) {
		triggerSelectionHaptic()
		const path = await actions.createRow(group, template)
		if (path) openNote(path, { reuseActive: true })
	}

	function toggleGroup(key: string) {
		setCollapsed((current) => {
			const next = new Set(current)
			if (next.has(key)) next.delete(key)
			else next.add(key)
			return next
		})
	}

	const newGroups = buildNewRowGroups(page?.templates ?? [], (template) => void createRow(null, template))
	const moreGroups = database ? buildDatabaseMoreGroups(database, () => setRenaming(true)) : []
	const openOptions = () => openDatabaseViewOptions(folderPath, page?.view.id)

	return (
		<>
			<ScrollView
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				keyboardDismissMode="on-drag"
				keyboardShouldPersistTaps="handled"
				style={{ backgroundColor: colors.background }}
			>
				{database ? (
					<>
						<DatabaseViewBar database={database} />
						<ActiveFilters database={database} />
						<DatabaseCollection
							collapsed={collapsed}
							database={database}
							onCreate={(group) => void createRow(group?.id ?? null, null)}
							onToggleGroup={toggleGroup}
						/>
					</>
				) : page === null ? (
					<EmptyState
						icon={{ name: "table", sf: "tablecells" }}
						description="This folder has no database view note yet. Use New database to turn it into one."
						title="Not a database"
					/>
				) : (
					<ActivityIndicator color={colors.tint} style={styles.loading} />
				)}
			</ScrollView>
			<Stack.Screen
				options={{
					headerRight: IS_IOS
						? undefined
						: () => <DatabaseHeaderAndroid moreGroups={moreGroups} onOptions={openOptions} />,
					title: name,
				}}
			/>
			<SearchBar
				hideWhenScrolling={false}
				onChangeText={(event) => setSearch(event.nativeEvent.text)}
				placeholder={`Search ${name}`}
			/>
			{IS_IOS ? (
				<DatabaseHeaderIos
					moreGroups={moreGroups}
					name={name}
					newGroups={newGroups}
					onOptions={openOptions}
				/>
			) : database ? (
				<DatabaseFabMenu groups={newGroups} />
			) : null}
			{database ? (
				<TextPromptDialog
					confirmLabel="Rename"
					initialValue={database.page.view.name}
					onCancel={() => setRenaming(false)}
					onConfirm={(next) => {
						setRenaming(false)
						if (next !== database.page.view.name) database.renameView(next)
					}}
					placeholder="View name"
					title="Rename view"
					visible={renaming}
				/>
			) : null}
		</>
	)
}

const styles = StyleSheet.create({
	activeFilters: {
		flexDirection: "row",
		flexWrap: "wrap",
		gap: 8,
		paddingBottom: 8,
		paddingHorizontal: 16,
	},
	content: {
		paddingBottom: 140,
	},
	loading: {
		marginTop: 40,
	},
})
