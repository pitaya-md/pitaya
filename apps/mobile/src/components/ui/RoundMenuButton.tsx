import { StyleSheet } from "react-native"

import { MenuTrigger } from "@/components/ui/MenuTrigger"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { type IconName, SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

/** The round glass button that floats over a screen of Android and opens a menu. */
export function RoundMenuButton({
	accessibilityLabel,
	groups,
	icon,
}: {
	accessibilityLabel: string
	groups: MenuGroup[]
	icon: IconName
}) {
	const { colors, glass } = useMobileColors()
	return (
		<MenuTrigger
			accessibilityLabel={accessibilityLabel}
			groups={groups}
			style={[styles.button, glass.control]}
		>
			<SymbolIcon color={colors.label} name={icon} size={24} />
		</MenuTrigger>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 29,
		height: 58,
		justifyContent: "center",
		width: 58,
	},
})
