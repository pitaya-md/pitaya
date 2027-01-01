import { Stack } from "expo-router"
import { useMemo, useState } from "react"
import { Platform, SectionList, StyleSheet, Text, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { EmptyState } from "@/components/ui/EmptyState"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { SegmentedControl } from "@/components/ui/SegmentedControl"
import { openSettings, openTask } from "@/features/navigation/routes"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { TaskRow, taskRowPosition } from "@/features/today/TaskRow"
import { openQuickAdd, toggleTask } from "@/features/today/taskActions"
import { useTasks } from "@/features/today/tasksStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { Task, TaskSection } from "@/platform/tasks"

const IS_IOS = Platform.OS === "ios"

type TodayTabKey = "today" | "upcoming" | "inbox"

const emptyTitles: Record<TodayTabKey, string> = {
	inbox: "Inbox is empty",
	today: "Nothing left for today",
	upcoming: "Nothing in the next 7 days",
}

function countTasks(sections: TaskSection[]): number {
	return sections.reduce((count, section) => count + section.tasks.length, 0)
}

function openNotificationSettings(): void {
	openSettings("notifications")
}

function TaskSectionHeader({ section }: { section: TaskSection }) {
	const { colors } = useMobileColors()
	const color = section.tasks[0]?.isLate ? colors.destructiveText : colors.secondaryLabel
	return (
		<View style={styles.sectionHeader}>
			<Text style={[styles.sectionTitle, { color }]}>{section.title}</Text>
			<Text style={[styles.sectionTitle, { color }]}>{section.tasks.length}</Text>
		</View>
	)
}

function TodayHeaderIos() {
	return (
		<>
			<Stack.Toolbar placement="right">
				<Stack.Toolbar.Button
					accessibilityLabel="Notification settings"
					icon="bell"
					onPress={openNotificationSettings}
				/>
				<Stack.Toolbar.Button accessibilityLabel="New task" icon="plus" onPress={openQuickAdd} />
			</Stack.Toolbar>
		</>
	)
}

function TodayHeaderAndroid() {
	return (
		<Stack.Screen
			options={{
				headerRight: () => (
					<HeaderActions>
						<HeaderIconButton
							accessibilityLabel="Notification settings"
							icon={{ name: "bell", sf: "bell" }}
							onPress={openNotificationSettings}
						/>
						<HeaderIconButton
							accessibilityLabel="New task"
							icon={{ name: "plus", sf: "plus" }}
							onPress={openQuickAdd}
						/>
					</HeaderActions>
				),
			}}
		/>
	)
}

export function TodayScreen() {
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const tabBarSpace = useTabBarSpace()
	const [tab, setTab] = useState<TodayTabKey>("today")
	const { dueCount, today, undated, upcoming, vaultPath } = useTasks()
	const shown = { inbox: undated, today, upcoming }[tab]
	const sections = useMemo(
		() => shown.map((section) => ({ ...section, data: section.tasks, key: section.title })),
		[shown],
	)

	const tabOptions: { label: string; value: TodayTabKey }[] = [
		{ label: `Today ${dueCount}`, value: "today" },
		{ label: `Upcoming ${countTasks(upcoming)}`, value: "upcoming" },
		{ label: `Inbox ${countTasks(undated)}`, value: "inbox" },
	]

	const handleToggle = (task: Task) => {
		void toggleTask(task)
	}

	const handleOpen = (task: Task) => {
		openTask(task.id)
	}

	return (
		<>
			<SectionList
				contentContainerStyle={{ paddingBottom: IS_IOS ? insets.bottom + 40 : tabBarSpace + 32 }}
				contentInsetAdjustmentBehavior="automatic"
				keyExtractor={(task) => task.id}
				ListEmptyComponent={
					vaultPath ? (
						<EmptyState
							icon={{ name: "circle-check", sf: "checkmark.circle" }}
							title={emptyTitles[tab]}
						/>
					) : undefined
				}
				ListHeaderComponent={
					<SegmentedControl
						accessibilityLabel="Task views"
						onChange={setTab}
						options={tabOptions}
						style={styles.segments}
						value={tab}
					/>
				}
				renderItem={({ index, item, section }) => (
					<TaskRow
						onPress={handleOpen}
						onToggle={handleToggle}
						position={taskRowPosition(index, section.data.length)}
						task={item}
					/>
				)}
				renderSectionHeader={({ section }) => <TaskSectionHeader section={section} />}
				sections={sections}
				stickySectionHeadersEnabled={false}
				style={{ backgroundColor: colors.groupedBackground }}
			/>
			<Stack.Screen options={{ title: "Today" }} />
			{IS_IOS ? <TodayHeaderIos /> : <TodayHeaderAndroid />}
		</>
	)
}

const styles = StyleSheet.create({
	sectionHeader: {
		alignItems: "center",
		flexDirection: "row",
		justifyContent: "space-between",
		marginBottom: 8,
		marginHorizontal: IS_IOS ? 36 : 32,
		marginTop: 20,
	},
	sectionTitle: {
		fontSize: IS_IOS ? 13 : 14,
		fontWeight: IS_IOS ? "400" : "500",
		letterSpacing: IS_IOS ? 0 : 0.1,
		lineHeight: IS_IOS ? 18 : 20,
	},
	segments: {
		marginHorizontal: 16,
		marginTop: IS_IOS ? 8 : 4,
	},
})
