import { consumePendingOnboardingNote, useFolderEntries, useVaultStore } from "@pitaya/core"
import { Stack } from "expo-router"
import { useEffect, useMemo, useState } from "react"
import {
	type NativeScrollEvent,
	type NativeSyntheticEvent,
	Platform,
	Pressable,
	RefreshControl,
	SectionList,
	StyleSheet,
	Text,
} from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { EmptyState } from "@/components/ui/EmptyState"
import { GroupedSectionHeader } from "@/components/ui/GroupedList"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { toolbarMenuGroups } from "@/components/ui/toolbarMenuGroups"
import { promptNewFolder } from "@/features/file-explorer/entryActions"
import { useVaultDisplayName } from "@/features/file-explorer/vaultDisplayName"
import { FilesItemRow } from "@/features/files/FilesItemRow"
import { createNoteIn, refreshVaultFiles } from "@/features/files/filesActions"
import { buildCreateMenuGroups } from "@/features/files/filesMenus"
import { AllFilesRow } from "@/features/home/AllFilesRow"
import { HomeTop } from "@/features/home/HomeTop"
import { PluginViewRow } from "@/features/home/PluginViewRow"
import { type HomeItem, useHomeSections } from "@/features/home/useHomeSections"
import { openBookmarks, openNote, openSettings } from "@/features/navigation/routes"
import { useMinute } from "@/hooks/useMinute"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"
const TITLE_HEIGHT = 41

function openSettingsHome(): void {
	openSettings()
}

function itemKey(item: HomeItem): string {
	if (item.kind === "all-files") return item.kind
	return item.kind === "plugin" ? item.view.key : item.entry.path
}

function HomeHeaderIos({ createGroups }: { createGroups: MenuGroup[] }) {
	return (
		<Stack.Toolbar placement="right">
			<Stack.Toolbar.Menu accessibilityLabel="Create" icon="plus" title="Create">
				{toolbarMenuGroups(createGroups)}
			</Stack.Toolbar.Menu>
			<Stack.Toolbar.Button
				accessibilityLabel="Settings"
				icon="person.crop.circle"
				onPress={openSettingsHome}
			/>
		</Stack.Toolbar>
	)
}

function HomeHeaderAndroid({ createGroups }: { createGroups: MenuGroup[] }) {
	return (
		<HeaderActions>
			<NativeMenu
				accessibilityLabel="Create"
				groups={createGroups}
				icon={{ name: "plus", sf: "plus" }}
			/>
			<HeaderIconButton
				accessibilityLabel="Settings"
				icon={{ name: "circle-user", sf: "person.crop.circle" }}
				onPress={openSettingsHome}
			/>
		</HeaderActions>
	)
}

function AllBookmarksButton() {
	const { colors } = useMobileColors()
	return (
		<Pressable accessibilityRole="button" hitSlop={12} onPress={openBookmarks}>
			<Text style={[styles.sectionAction, { color: colors.tint }]}>See all</Text>
		</Pressable>
	)
}

function useTitleScrolledAway() {
	const insets = useSafeAreaInsets()
	const [scrolledAway, setScrolledAway] = useState(false)
	const titleEnd = IS_IOS ? TITLE_HEIGHT - insets.top - 44 : TITLE_HEIGHT
	return {
		onScroll: ({ nativeEvent }: NativeSyntheticEvent<NativeScrollEvent>) =>
			setScrolledAway(nativeEvent.contentOffset.y > titleEnd),
		scrolledAway,
	}
}

export function HomeScreen() {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const vaultName = useVaultDisplayName()
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const pendingOnboardingNotePath = useVaultStore((state) => state.pendingOnboardingNotePath)
	const rootEntries = useFolderEntries(vaultPath)
	const now = useMinute()
	const sections = useHomeSections(now)
	const { onScroll, scrolledAway } = useTitleScrolledAway()
	const [refreshing, setRefreshing] = useState(false)

	useEffect(() => {
		if (pendingOnboardingNotePath) consumePendingOnboardingNote(openNote)
	}, [pendingOnboardingNotePath])

	const createGroups = useMemo(() => {
		const siblingNames = new Set(rootEntries.map((entry) => entry.name.toLocaleLowerCase()))
		return buildCreateMenuGroups({
			onNewFolder: () => promptNewFolder(vaultPath),
			onNewNote: () => void createNoteIn(vaultPath, siblingNames),
		})
	}, [rootEntries, vaultPath])

	return (
		<>
			<Stack.Screen
				options={{
					headerRight: IS_IOS ? undefined : () => <HomeHeaderAndroid createGroups={createGroups} />,
					title: scrolledAway ? vaultName : "",
				}}
			/>
			{IS_IOS ? <HomeHeaderIos createGroups={createGroups} /> : null}
			<SectionList
				contentContainerStyle={[styles.content, { paddingBottom: tabBarSpace + 32 }]}
				contentInsetAdjustmentBehavior="automatic"
				keyExtractor={itemKey}
				ListEmptyComponent={
					<EmptyState
						description="Create your first note with the plus button."
						icon={{ name: "file-text", sf: "note.text" }}
						title="No notes yet"
					/>
				}
				ListHeaderComponent={<HomeTop now={now} />}
				onScroll={onScroll}
				refreshControl={
					<RefreshControl
						onRefresh={() => void refreshVaultFiles(setRefreshing)}
						refreshing={refreshing}
						tintColor={colors.tint}
					/>
				}
				renderItem={({ index, item, section }) => {
					const first = index === 0
					const last = index === section.data.length - 1
					if (item.kind === "all-files") return <AllFilesRow first={first} last={last} />
					return item.kind === "plugin" ? (
						<PluginViewRow first={first} item={item.view} last={last} />
					) : (
						<FilesItemRow first={first} item={item} last={last} />
					)
				}}
				renderSectionHeader={({ section }) => (
					<GroupedSectionHeader
						trailing={section.key === "bookmarks" ? <AllBookmarksButton /> : undefined}
					>
						{section.title}
					</GroupedSectionHeader>
				)}
				scrollEventThrottle={32}
				sections={sections}
				stickySectionHeadersEnabled={false}
				style={{ backgroundColor: colors.groupedBackground }}
			/>
		</>
	)
}

const styles = StyleSheet.create({
	content: {
		paddingBottom: 32,
	},
	sectionAction: {
		fontSize: 15,
		lineHeight: 20,
	},
})
