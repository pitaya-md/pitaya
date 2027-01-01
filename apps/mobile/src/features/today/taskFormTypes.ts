import type { ReactNode } from "react"

import type { SymbolName } from "@/components/ui/Symbol"

export interface ChoiceOption<T extends string = string> {
	label: string
	value: T
}

export interface TaskFormProps {
	autoFocus?: boolean
	children: ReactNode
	initialTitle: string
	onSubmitTitle?: () => void
	onTitleChange: (title: string) => void
	placeholder: string
}

export interface ChoiceRowProps<T extends string = string> {
	disabled?: boolean
	icon?: SymbolName
	onChange: (value: T) => void
	options: ChoiceOption<T>[]
	title: string
	value: T
}

export interface DateRowProps {
	icon?: SymbolName
	onChange: (date: string | null) => void
	title: string
	today: string
	value: string | null
	/** Such as `Tomorrow`. */
	valueLabel: string | null
}
