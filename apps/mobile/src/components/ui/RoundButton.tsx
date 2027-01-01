import { Pressable, StyleSheet } from "react-native"

import { type IconName, SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

/** A quiet round button that floats over a screen. */
export function RoundButton({
	accessibilityLabel,
	icon,
	onPress,
}: {
	accessibilityLabel: string
	icon: IconName
	onPress: () => void
}) {
	const { colors, glass } = useMobileColors()
	return (
		<Pressable
			accessibilityLabel={accessibilityLabel}
			accessibilityRole="button"
			onPress={onPress}
			style={({ pressed }) => [styles.button, glass.control, { opacity: pressed ? 0.6 : 1 }]}
		>
			<SymbolIcon color={colors.label} name={icon} size={22} />
		</Pressable>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 25,
		height: 50,
		justifyContent: "center",
		width: 50,
	},
})
