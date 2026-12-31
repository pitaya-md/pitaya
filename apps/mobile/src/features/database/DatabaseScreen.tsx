import { getBaseName } from "@pitaya/core"
import type { DatabaseFilter, DatabaseGroup } from "@pitaya/properties/database"
import { Stack, useLocalSearchParams } from "expo-router"
import { useMemo, useState } from "react"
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
import {
	type DatabaseRowTemplateChoice,
	listDatabaseRowTemplates,
} from "@/features/database/databaseAdapter"
import { DatabaseBoardView } from "@/features/database/DatabaseBoardView"
import { DatabaseCalendarView } from "@/features/database/DatabaseCalendarView"
import { DatabaseFabMenu } from "@/features/database/DatabaseFabMenu"
import { describeFilter, sameFilter } from "@/features/database/databaseFormat"
import { DatabaseGalleryView } from "@/features/database/DatabaseGalleryView"
import { buildDatabaseMoreGroups, buildNewRowGroups } from "@/features/database/databaseMenus"
import { openDatabaseViewOptions, readParam } from "@/features/database/databaseNavigation"
import {
	type DatabaseCollectionProps,
	DatabaseTableView,
} from "@/features/database/DatabaseTableView"
import { DatabaseViewBar } from "@/features/database/DatabaseViewBar"
import { type DatabaseViewModel, useDatabaseView } from "@/features/database/useDatabaseView"
import { openNote } from "@/features/navigation/routes"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { useMobileColors } from "@/hooks/useMobileColors"
import { triggerSelectionHaptic } from "@/utils/haptics"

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
function ActiveFilters({ model }: { model: DatabaseViewModel }) {
	const filters = model.activeView?.filters ?? []
	if (filters.length === 0) return null
	const remove = (filter: DatabaseFilter) => {
		triggerSelectionHaptic()
		model.updateView((current) => {
			const next = (current.filters ?? []).filter((item) => !sameFilter(item, filter))
			return { ...current, filters: next.length ? next : undefined }
		})
	}
	return (
		<View accessibilityLabel="Active filters" style={styles.activeFilters}>
			{filters.map((filter) => {
				const label = describeFilter(filter, model.resolved, model.authorConfig)
				const text = `${label.property} ${label.operator}${label.value ? ` ${label.value}` : ""}`
				return (
					<FilterChip
						accessibilityLabel={`Remove filter ${text}`}
						key={`${filter.key}-${filter.op}-${JSON.stringify(filter.value)}`}
						label={text}
						onRemove={() => remove(filter)}
						selected
					/>
				)
			})}
		</View>
	)
}

function DatabaseCollection(props: DatabaseCollectionProps) {
	const { colors } = useMobileColors()
	const { model, onCreate } = props
	if (model.loading) return <ActivityIndicator color={colors.tint} style={styles.loading} />
	switch (model.activeView?.type) {
		case "board":
			return <DatabaseBoardView model={model} onCreate={onCreate} />
		case "calendar":
			return <DatabaseCalendarView model={model} />
		case "gallery":
			return <DatabaseGalleryView model={model} />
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
	const model = useDatabaseView(folderPath, readParam(params.view), search)
	const { activeView } = model
	const name = model.entry?.name ?? getBaseName(folderPath)
	const templates = useMemo(() => listDatabaseRowTemplates(model.config), [model.config])

	async function createRow(group: DatabaseGroup | null, template?: DatabaseRowTemplateChoice) {
		triggerSelectionHaptic()
		const created = await model.createRow(group, template)
		if (created) openNote(created.path, { reuseActive: true })
	}

	function toggleGroup(key: string) {
		setCollapsed((current) => {
			const next = new Set(current)
			if (next.has(key)) next.delete(key)
			else next.add(key)
			return next
		})
	}

	const newGroups = buildNewRowGroups(templates, (template) => void createRow(null, template))
	const moreGroups = buildDatabaseMoreGroups(model, () => setRenaming(true))
	const openOptions = () => openDatabaseViewOptions(folderPath, activeView?.id)

	return (
		<>
			<ScrollView
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				keyboardDismissMode="on-drag"
				keyboardShouldPersistTaps="handled"
				style={{ backgroundColor: colors.background }}
			>
				{model.entry ? (
					<>
						<DatabaseViewBar model={model} />
						<ActiveFilters model={model} />
						<DatabaseCollection
							collapsed={collapsed}
							model={model}
							onCreate={(group) => void createRow(group)}
							onToggleGroup={toggleGroup}
						/>
					</>
				) : model.registryReady ? (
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
			) : model.entry ? (
				<DatabaseFabMenu groups={newGroups} />
			) : null}
			{activeView ? (
				<TextPromptDialog
					confirmLabel="Rename"
					initialValue={activeView.name}
					onCancel={() => setRenaming(false)}
					onConfirm={(next) => {
						setRenaming(false)
						if (next !== activeView.name) model.renameView(activeView, next)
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
