import type { ReactNode } from "react"

import type { SymbolName } from "@/components/ui/Symbol"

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
	symbol: SymbolName
	title: string
}

export interface StepFieldProps {
	autoFocus?: boolean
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
