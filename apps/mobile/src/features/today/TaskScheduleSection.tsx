import { FormSection } from "@/components/ui/Form"
import { ChoiceRow, DateRow } from "@/features/today/TaskFormControls"
import {
	NONE,
	remindChoices,
	repeatChoices,
	timeChoices,
	withCurrent,
} from "@/features/today/taskOptions"
import { type TaskAnswer, type TaskForm, toLocalDate } from "@/platform/tasks"

interface TaskScheduleSectionProps {
	form: TaskForm
	onAnswer: (answer: TaskAnswer) => void
}

const orNull = (choice: string) => (choice === NONE ? null : choice)

export function TaskScheduleSection({ form, onAnswer }: TaskScheduleSectionProps) {
	const time = form.time ?? NONE
	const repeat = form.repeat ?? NONE
	const { remind } = form
	return (
		<FormSection>
			<DateRow
				icon={{ name: "calendar", sf: "calendar" }}
				onChange={(due) => onAnswer({ due })}
				title="Due date"
				today={toLocalDate(new Date())}
				value={form.due}
				valueLabel={form.day}
			/>
			{form.due ? (
				<ChoiceRow
					icon={{ name: "clock", sf: "clock" }}
					onChange={(choice) => {
						if (choice !== time) onAnswer({ time: orNull(choice) })
					}}
					options={withCurrent(timeChoices, time, time)}
					title="Time"
					value={time}
				/>
			) : null}
			<ChoiceRow
				icon={{ name: "repeat", sf: "repeat" }}
				onChange={(choice) => {
					if (choice !== repeat) onAnswer({ repeat: orNull(choice) })
				}}
				options={withCurrent(repeatChoices, repeat, form.repeatLabel ?? repeat)}
				title="Repeat"
				value={repeat}
			/>
			<ChoiceRow
				disabled={!form.due}
				icon={{ name: "bell", sf: "bell" }}
				onChange={(choice) => {
					if (choice !== remind) onAnswer({ remind: choice })
				}}
				options={withCurrent(remindChoices, remind, form.remindLabel ?? remind)}
				title="Remind me"
				value={remind}
			/>
		</FormSection>
	)
}
