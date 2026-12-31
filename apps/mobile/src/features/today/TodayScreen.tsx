import type { Task } from "@pitaya/tasks"
import { Stack } from "expo-router"
import { useState } from "react"
import { Platform, SectionList, StyleSheet, Text, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { EmptyState } from "@/components/ui/EmptyState"
import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { SegmentedControl } from "@/components/ui/SegmentedControl"
import { openSettings, openTask } from "@/features/navigation/routes"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { openQuickAdd } from "@/features/today/quickAddActions"
import { TaskRow, taskRowPosition } from "@/features/today/TaskRow"
import {
	completeTask,
	type TaskSection,
	type TodayTabKey,
	todayEmptyTitles,
	useTodayTasks,
} from "@/features/today/useTodayTasks"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"

function openNotificationSettings(): void {
	openSettings("notifications")
}

function TaskSectionHeader({ section }: { section: TaskSection }) {
	const { colors } = useMobileColors()
	const color = section.overdue ? colors.destructiveText : colors.secondaryLabel
	return (
		<View style={styles.sectionHeader}>
			<Text style={[styles.sectionTitle, { color }]}>{section.title}</Text>
			<Text style={[styles.sectionTitle, { color }]}>{section.data.length}</Text>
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
	const { counts, inboxPath, sections, today, untimedReminderTime } = useTodayTasks(tab)

	const tabOptions: { label: string; value: TodayTabKey }[] = [
		{ label: `Today ${counts.today}`, value: "today" },
		{ label: `Upcoming ${counts.upcoming}`, value: "upcoming" },
		{ label: `Inbox ${counts.inbox}`, value: "inbox" },
	]

	const handleToggle = (task: Task) => {
		void completeTask(task, inboxPath)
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
					<EmptyState
						icon={{ name: "circle-check", sf: "checkmark.circle" }}
						title={todayEmptyTitles[tab]}
					/>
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
						inboxPath={inboxPath}
						onPress={handleOpen}
						onToggle={handleToggle}
						position={taskRowPosition(index, section.data.length)}
						showDate={section.showDate}
						task={item}
						today={today}
						untimedReminderTime={untimedReminderTime}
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
