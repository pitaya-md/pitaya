import { Stack, useLocalSearchParams } from "expo-router"
import { useState } from "react"
import { Platform, RefreshControl, SectionList, StyleSheet, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { GroupedSectionHeader } from "@/components/ui/GroupedList"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { toolbarMenuGroups } from "@/components/ui/toolbarMenuGroups"
import { promptNewFolder } from "@/features/file-explorer/entryActions"
import { FilesItemRow } from "@/features/files/FilesItemRow"
import { refreshVaultFiles } from "@/features/files/filesActions"
import { captureNote } from "@/features/note/noteCapture"
import { buildCreateMenuGroups, buildFilesMoreMenuGroups } from "@/features/files/filesMenus"
import { useFilesScreenModel } from "@/features/files/useFilesScreenModel"
import { useMinute } from "@/hooks/useMinute"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"

function FilesHeaderIos({
	createGroups,
	moreGroups,
}: {
	createGroups: MenuGroup[]
	moreGroups: MenuGroup[]
}) {
	return (
		<Stack.Toolbar placement="right">
			<Stack.Toolbar.Menu accessibilityLabel="Create" icon="plus" title="Create">
				{toolbarMenuGroups(createGroups)}
			</Stack.Toolbar.Menu>
			<Stack.Toolbar.Menu accessibilityLabel="More" icon="ellipsis" title="More">
				{toolbarMenuGroups(moreGroups)}
			</Stack.Toolbar.Menu>
		</Stack.Toolbar>
	)
}

function FilesHeaderAndroid({
	createGroups,
	moreGroups,
}: {
	createGroups: MenuGroup[]
	moreGroups: MenuGroup[]
}) {
	return (
		<HeaderActions>
			<NativeMenu
				accessibilityLabel="Create"
				groups={createGroups}
				icon={{ name: "plus", sf: "plus" }}
			/>
			<NativeMenu
				accessibilityLabel="More"
				groups={moreGroups}
				icon={{ name: "more-horizontal", sf: "ellipsis" }}
			/>
		</HeaderActions>
	)
}

export function FilesScreen() {
	const params = useLocalSearchParams<{ path?: string | string[] }>()
	const folderPath = Array.isArray(params.path) ? (params.path[0] ?? null) : (params.path ?? null)
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const model = useFilesScreenModel(folderPath, useMinute())
	const [refreshing, setRefreshing] = useState(false)

	const createGroups = buildCreateMenuGroups({
		onNewFolder: () => promptNewFolder(model.currentPath),
		onNewNote: () => void captureNote(model.currentPath),
	})
	const moreGroups = buildFilesMoreMenuGroups(model.sortOrder, model.isRoot)

	return (
		<View style={[styles.root, { backgroundColor: colors.groupedBackground }]}>
			<Stack.Screen
				options={{
					title: model.title,
					headerRight: IS_IOS
						? undefined
						: () => <FilesHeaderAndroid createGroups={createGroups} moreGroups={moreGroups} />,
				}}
			/>
			{IS_IOS ? <FilesHeaderIos createGroups={createGroups} moreGroups={moreGroups} /> : null}
			<SectionList
				contentContainerStyle={[styles.content, { paddingBottom: tabBarSpace + 32 }]}
				contentInsetAdjustmentBehavior="automatic"
				keyExtractor={(item) => item.entry.path}
				ListEmptyComponent={
					<EmptyState
						icon={
							model.isRoot
								? { name: "file-text", sf: "doc.text" }
								: { name: "folder-open", sf: "folder" }
						}
						title={model.isRoot ? "No notes yet" : "This folder is empty"}
					/>
				}
				refreshControl={
					<RefreshControl
						onRefresh={() => void refreshVaultFiles(setRefreshing)}
						refreshing={refreshing}
						tintColor={colors.tint}
					/>
				}
				renderItem={({ index, item, section }) => (
					<FilesItemRow
						first={index === 0}
						item={item}
						last={index === section.data.length - 1}
					/>
				)}
				renderSectionHeader={({ section }) => (
					<GroupedSectionHeader>{section.title}</GroupedSectionHeader>
				)}
				sections={model.sections}
				stickySectionHeadersEnabled={false}
			/>
		</View>
	)
}

const styles = StyleSheet.create({
	content: {
		paddingBottom: 32,
	},
	root: {
		flex: 1,
	},
})
