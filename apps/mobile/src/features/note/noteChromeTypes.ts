import type { MenuGroup } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"

export interface FormatMenuProps {
	groups: MenuGroup[]
	onClose: () => void
}

export interface KeyboardToolbarAction {
	key: string
	label: string
	icon: SymbolName
	onPress: () => void
}

export interface KeyboardToolbarProps {
	actions: KeyboardToolbarAction[]
	more: MenuGroup[]
	isMenuOpen: boolean
	onHideKeyboard: () => void
	onToggleMenu: () => void
}
