import { StyleSheet } from "react-native"

import { MenuTrigger } from "@/components/ui/MenuTrigger"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { type IconName, SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

/** The round button that floats over a screen of Android and opens a menu. */
export function RoundMenuButton({
	accessibilityLabel,
	groups,
	icon,
}: {
	accessibilityLabel: string
	groups: MenuGroup[]
	icon: IconName
}) {
	const { colors } = useMobileColors()
	return (
		<MenuTrigger
			accessibilityLabel={accessibilityLabel}
			groups={groups}
			style={[styles.button, { backgroundColor: colors.inverseSurface }]}
		>
			<SymbolIcon color={colors.inverseOnSurface} name={icon} size={24} />
		</MenuTrigger>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 28,
		height: 56,
		justifyContent: "center",
		width: 56,
	},
})
