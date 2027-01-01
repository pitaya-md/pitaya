import type { SFSymbol as ExpoSFSymbol } from "expo-symbols"
import type { ReactNode } from "react"

import type { SymbolName } from "@/components/ui/Symbol"

export type SFSymbol = ExpoSFSymbol

export type MenuIcon = SymbolName

export interface MenuItem {
	key: string
	label: string
	subtitle?: string
	icon?: MenuIcon
	checked?: boolean
	destructive?: boolean
	disabled?: boolean
	onPress: () => void
}

export type MenuGroup = MenuItem[]

export interface NativeMenuProps {
	accessibilityLabel: string
	groups: MenuGroup[]
	header?: string
	icon?: MenuIcon
	title?: string
	anchorStyle?: "glass" | "plain"
	/** Only Android calls it, where an open menu puts the keyboard away. */
	onOpenChange?: (isOpen: boolean) => void
}

export interface ValueMenuProps {
	accessibilityLabel: string
	/** How Android shows the value. iOS shows the title as text, like its own menus. */
	children: ReactNode
	empty: boolean
	groups: MenuGroup[]
	title: string
}
