import { StyleSheet } from "react-native"

import { MenuTrigger } from "@/components/ui/MenuTrigger"
import type { ValueMenuProps } from "@/components/ui/menuTypes"

/** A value inside a row that opens its choices where it stands. */
export function ValueMenu({ accessibilityLabel, children, groups }: ValueMenuProps) {
	return (
		<MenuTrigger accessibilityLabel={accessibilityLabel} groups={groups} style={styles.trigger}>
			{children}
		</MenuTrigger>
	)
}

const styles = StyleSheet.create({
	trigger: {
		alignItems: "flex-start",
		justifyContent: "center",
		minHeight: 44,
	},
})
