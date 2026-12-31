import type { SymbolName } from "@/components/ui/Symbol"

export interface HeaderIconButtonProps {
	accessibilityLabel: string
	badge?: string
	icon: SymbolName
	onPress: () => void
	prominent?: boolean
}
