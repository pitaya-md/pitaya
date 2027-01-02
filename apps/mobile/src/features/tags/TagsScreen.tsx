import { type Href, Stack } from "expo-router"
import { useMemo, useState } from "react"
import { ActivityIndicator, FlatList, Platform, StyleSheet, Text, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { SearchBar } from "@/components/ui/SearchBar"
import { SymbolIcon } from "@/components/ui/Symbol"
import { openSearch, openTagPage } from "@/features/navigation/routes"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { ListCell, listCellStyles, ListSectionHeader } from "@/features/search/ListCell"
import { RowContextMenu } from "@/features/search/RowContextMenu"
import { promptRenameTag, setTagColorInVault } from "@/features/tags/tagActions"
import {
	getTagColorChoices,
	resolveTagColor,
	useCanChangeTagColors,
} from "@/features/tags/tagColors"
import { useMobileColors } from "@/hooks/useMobileColors"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { selectUsedTags, useTagsStore } from "@/stores/tagsStore"
import { useVaultStore } from "@/stores/vaultStore"

const IS_IOS = Platform.OS === "ios"

type TagSort = "count" | "name"

interface TagListItem {
	tag: string
	color: string | null
	count: number
}

const sortLabels: Record<TagSort, string> = {
	count: "Most notes",
	name: "Name",
}
const sortOrders = Object.keys(sortLabels) as TagSort[]

export function TagsScreen() {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const tags = useTagsStore((state) => state.tags)
	const tagColors = useTagsStore((state) => state.tagColors)
	const [filter, setFilter] = useState("")
	const [sort, setSort] = useState<TagSort>("count")
	const indexReady = useNoteIndexStore((state) => state.vaultPath === vaultPath)
	const colorChoices = getTagColorChoices()
	const canChangeColor = useCanChangeTagColors(vaultPath)

	const needle = filter.trim().replace(/^#/, "").toLowerCase()
	const items = useMemo<TagListItem[]>(() => {
		const list: TagListItem[] = needle
			? selectUsedTags({ tags })
					.filter(({ tag }) => tag.includes(needle))
					.map(({ notes, tag }) => ({ tag, color: tagColors[tag] ?? null, count: notes }))
			: tags
					.filter(({ tag }) => !tag.includes("/"))
					.map(({ notesWithin, tag }) => ({
						tag,
						color: tagColors[tag] ?? null,
						count: notesWithin,
					}))
		if (sort === "name") return [...list].sort((a, b) => a.tag.localeCompare(b.tag))
		return list
	}, [needle, sort, tagColors, tags])

	return (
		<>
			<FlatList
				contentContainerStyle={[styles.content, { paddingBottom: tabBarSpace + 32 }]}
				contentInsetAdjustmentBehavior="automatic"
				data={items}
				keyboardDismissMode="on-drag"
				keyboardShouldPersistTaps="handled"
				keyExtractor={(item) => item.tag}
				ListEmptyComponent={
					needle ? (
						<EmptyState
							icon={{ name: "search", sf: "magnifyingglass" }}
							title={`No tags match “${filter.trim()}”`}
						/>
					) : !indexReady ? (
						<View style={styles.loading}>
							<ActivityIndicator color={colors.tint} />
						</View>
					) : (
						<EmptyState
							description="Add #tags to your notes to see them here."
							icon={{ name: "hash", sf: "number" }}
							title="No tags yet"
						/>
					)
				}
				ListHeaderComponent={
					items.length > 0 ? (
						<ListSectionHeader>
							{`${items.length} ${items.length === 1 ? "tag" : "tags"}`}
						</ListSectionHeader>
					) : undefined
				}
				renderItem={({ item, index }) => (
					<RowContextMenu
						entries={[
							{
								icon: "magnifyingglass",
								key: "search",
								label: "Search in tag",
								onPress: () => openSearch({ tag: item.tag }),
							},
							{
								icon: "pencil",
								key: "rename",
								label: "Rename…",
								onPress: () => promptRenameTag(vaultPath, item.tag),
							},
							{
								actions: colorChoices.map((choice) => ({
									disabled: !canChangeColor,
									isOn: item.color === choice.value,
									key: choice.label,
									label: choice.label,
									onPress: () => setTagColorInVault(vaultPath, item.tag, choice.value),
								})),
								icon: "paintpalette",
								key: "colour",
								label: "Colour",
							},
						]}
						href={{ pathname: "/tag", params: { tag: item.tag } } as Href}
						onPress={() => openTagPage(item.tag)}
					>
						{(onPress) => (
							<ListCell
								first={index === 0}
								last={index === items.length - 1}
								onPress={onPress}
								separatorInset={56}
							>
								<View style={styles.dotWrap}>
									<View
										style={[styles.dot, { backgroundColor: resolveTagColor(item.color, colors) }]}
									/>
								</View>
								<Text
									numberOfLines={1}
									style={[listCellStyles.title, styles.name, { color: colors.label }]}
								>
									{item.tag}
								</Text>
								<Text style={[listCellStyles.value, { color: colors.secondaryLabel }]}>
									{String(item.count)}
								</Text>
								<SymbolIcon
									color={colors.tertiaryLabel}
									name="chevron-right"
									size={IS_IOS ? 13 : 24}
								/>
							</ListCell>
						)}
					</RowContextMenu>
				)}
				style={{ backgroundColor: colors.groupedBackground }}
			/>
			{IS_IOS ? (
				<>
					<SearchBar
						autoCapitalize="none"
						onCancelButtonPress={() => setFilter("")}
						onChangeText={(event) => setFilter(event.nativeEvent.text)}
						placeholder="Filter tags"
					/>
					<Stack.Toolbar placement="right">
						<Stack.Toolbar.Menu
							accessibilityLabel="Sort"
							icon="arrow.up.arrow.down"
							title="Sort by"
						>
							<Stack.Toolbar.Menu inline title="Sort by">
								{sortOrders.map((order) => (
									<Stack.Toolbar.MenuAction
										isOn={sort === order}
										key={order}
										onPress={() => setSort(order)}
									>
										{sortLabels[order]}
									</Stack.Toolbar.MenuAction>
								))}
							</Stack.Toolbar.Menu>
						</Stack.Toolbar.Menu>
					</Stack.Toolbar>
				</>
			) : (
				<Stack.Screen
					options={{
						headerRight: () => (
							<HeaderActions>
								<HeaderIconButton
									accessibilityLabel="Search tags"
									icon={{ name: "search", sf: "magnifyingglass" }}
									onPress={() => openSearch({ text: "tag:" })}
								/>
								<NativeMenu
									accessibilityLabel="Sort"
									groups={[
										sortOrders.map((order) => ({
											checked: sort === order,
											key: order,
											label: sortLabels[order],
											onPress: () => setSort(order),
										})),
									]}
									header="Sort by"
									icon={{ name: "arrow-down-up", sf: "arrow.up.arrow.down" }}
								/>
							</HeaderActions>
						),
					}}
				/>
			)}
		</>
	)
}

const styles = StyleSheet.create({
	content: {
		paddingBottom: 32,
	},
	dot: {
		borderRadius: 4,
		height: 14,
		width: 14,
	},
	dotWrap: {
		alignItems: "center",
		width: 28,
	},
	loading: {
		paddingVertical: 40,
	},
	name: {
		flex: 1,
	},
})
