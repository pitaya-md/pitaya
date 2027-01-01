import type { MenuGroup } from "@/components/ui/menuTypes"
import type { SymbolName } from "@/components/ui/Symbol"

export interface VaultActionsMenuProps {
	accessibilityLabel: string
	groups: MenuGroup[]
	icon: SymbolName
	subtitle?: string
	title: string
	value?: string
}
