import { useMemo, useState } from "react"
import { Alert } from "react-native"

import { FormRow, FormSection } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import { askForReminders } from "@/features/notifications/notificationPermissionPrompt"
import { dismissSheet } from "@/features/navigation/routes"
import { SheetToolbar } from "@/features/today/SheetToolbar"
import { TaskForm } from "@/features/today/TaskFormControls"
import { TaskScheduleSection } from "@/features/today/TaskScheduleSection"
import { addToInbox } from "@/features/today/taskActions"
import { NONE } from "@/features/today/taskOptions"
import { readTaskForm, type TaskAnswer } from "@/platform/tasks"
import { useSettings } from "@/features/settings/useSettings"

const PLACEHOLDER = "Call Ana tomorrow at 3pm"

export function QuickAddSheet() {
	const settings = useSettings((settings) => settings.tasks)
	const [text, setText] = useState("")
	const [answers, setAnswers] = useState<TaskAnswer[]>([])
	const [submitting, setSubmitting] = useState(false)
	const form = useMemo(() => readTaskForm(null, text, answers, settings), [text, answers, settings])
	const canAdd = form.title.length > 0 && !submitting

	const handleAdd = () => {
		if (!canAdd) return
		setSubmitting(true)
		void addToInbox(text, answers).then((added) => {
			if (added) {
				dismissSheet()
				toast("Added to Inbox")
				if (form.remind !== NONE) askForReminders()
				return
			}
			setSubmitting(false)
			Alert.alert("Couldn't add the task", "The vault's task inbox is not ready yet. Try again.")
		})
	}

	return (
		<>
			<SheetToolbar
				confirmDisabled={!canAdd}
				confirmLabel="Add"
				onCancel={dismissSheet}
				onConfirm={handleAdd}
				title="New task"
			/>
			<TaskForm
				autoFocus
				initialTitle=""
				onSubmitTitle={handleAdd}
				onTitleChange={setText}
				placeholder={PLACEHOLDER}
			>
				{form.saysWhen ? (
					<FormSection title="Detected">
						<FormRow
							icon={{ name: "list-checklist", sf: "checklist" }}
							title={form.title || "No title"}
						/>
					</FormSection>
				) : null}
				<TaskScheduleSection
					form={form}
					onAnswer={(answer) => setAnswers((current) => [...current, answer])}
				/>
			</TaskForm>
		</>
	)
}
