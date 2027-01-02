import type { ReactNode } from "react"

import type { SymbolName } from "@/components/ui/Symbol"

export type StepScheme = "light" | "dark" | "system"

export interface StepAction {
	label: string
	busy?: boolean
	disabled?: boolean
	onPress: () => void
}

/** One question of a flow, with its main button at the bottom. */
export interface StepScreenProps {
	children?: ReactNode
	links?: StepAction[]
	message?: string
	primary?: StepAction
	/** A sheet shows only its upper part, so there everything follows the title. */
	inSheet?: boolean
	/** The picture of Pitaya, on the welcome screen. */
	logo?: boolean
	symbol?: SymbolName
	title: string
}

export interface StepFieldProps {
	autoFocus?: boolean
	defaultValue?: string
	error?: string | null
	onChangeText: (value: string) => void
	onSubmit?: () => void
	placeholder: string
	secure?: boolean
}

export interface StepCodeProps {
	value: string
}

export interface StepToggleProps {
	label: string
	onValueChange: (value: boolean) => void
	value: boolean
}

export interface StepChoiceProps {
	detail?: string
	disabled?: boolean
	/** Without it the row only shows something. */
	onPress?: () => void
	selected?: boolean
	symbol?: SymbolName
	title: string
}

export interface StepNoteProps {
	children: string
}

export interface StepSpinnerProps {
	label: string
}
