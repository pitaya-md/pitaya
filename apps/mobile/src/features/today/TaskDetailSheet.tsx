import { useVaultStore } from "@pitaya/core"
import { joinPath } from "@pitaya/platform/utils"
import { useLocalSearchParams } from "expo-router"
import { useMemo, useState } from "react"
import { Alert, StyleSheet, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { FormRow, FormSection, FormToggle } from "@/components/ui/Form"
import { askForReminders } from "@/features/notifications/notificationPermissionPrompt"
import { dismissSheet, openNote } from "@/features/navigation/routes"
import { SheetToolbar } from "@/features/today/SheetToolbar"
import { TaskForm } from "@/features/today/TaskFormControls"
import { TaskScheduleSection } from "@/features/today/TaskScheduleSection"
import { deleteTask, saveTask } from "@/features/today/taskActions"
import { NONE } from "@/features/today/taskOptions"
import { findTask, useTasks } from "@/features/today/tasksStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import { readTaskForm, type Task, type TaskAnswer } from "@/platform/tasks"
import { useSettings } from "@/features/settings/useSettings"

function confirmDelete(task: Task, source: string): void {
	Alert.alert("Delete task?", `“${task.title}” will be removed from ${source}.`, [
		{ style: "cancel", text: "Cancel" },
		{
			onPress: () => {
				dismissSheet()
				void deleteTask(task)
			},
			style: "destructive",
			text: "Delete",
		},
	])
}

function openTaskNote(task: Task): void {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	dismissSheet()
	openNote(joinPath(vaultPath, task.path))
}

function TaskDetailForm({ task }: { task: Task }) {
	const settings = useSettings((settings) => settings.tasks)
	const [title, setTitle] = useState(task.title)
	const [isDone, setIsDone] = useState(task.isDone)
	const [answers, setAnswers] = useState<TaskAnswer[]>([])
	const form = useMemo(
		() => readTaskForm(task.source, title, answers, settings),
		[task.source, title, answers, settings],
	)
	const source = `${task.place}.md`

	const handleSave = () => {
		void saveTask(task, title, isDone, answers).then(() => {
			dismissSheet()
			if (answers.length > 0 && form.remind !== NONE) askForReminders()
		})
	}

	return (
		<>
			<SheetToolbar
				confirmLabel="Done"
				onCancel={dismissSheet}
				onConfirm={handleSave}
				title="Task"
			/>
			<TaskForm initialTitle={task.title} onTitleChange={setTitle} placeholder="Task">
				<FormSection>
					<FormToggle
						icon={{ name: "circle-check", sf: "checkmark.circle" }}
						onValueChange={setIsDone}
						title="Completed"
						value={isDone}
					/>
				</FormSection>
				<TaskScheduleSection
					form={form}
					onAnswer={(answer) => setAnswers((current) => [...current, answer])}
				/>
				<FormSection>
					<FormRow
						chevron
						icon={{ name: "file-text", sf: "doc.text" }}
						onPress={() => openTaskNote(task)}
						title="Open note"
						value={source}
					/>
					<FormRow
						destructive
						icon={{ name: "trash", sf: "trash" }}
						onPress={() => confirmDelete(task, source)}
						title="Delete task"
					/>
				</FormSection>
			</TaskForm>
		</>
	)
}

export function TaskDetailSheet() {
	const { colors } = useMobileColors()
	const { taskId } = useLocalSearchParams<{ taskId?: string }>()
	const tasks = useTasks()
	const task = taskId ? findTask(tasks, taskId) : undefined

	if (!task) {
		return (
			<View style={[styles.root, { backgroundColor: colors.groupedBackground }]}>
				<SheetToolbar onCancel={dismissSheet} title="Task" />
				<EmptyState
					description="The line was removed from its note or the note is no longer indexed."
					title="Task not found"
				/>
			</View>
		)
	}

	return <TaskDetailForm key={task.id} task={task} />
}

const styles = StyleSheet.create({
	root: {
		flex: 1,
	},
})
