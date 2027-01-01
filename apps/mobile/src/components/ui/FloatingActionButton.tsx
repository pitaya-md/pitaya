import { Pressable, StyleSheet, Text } from "react-native"

import type { FloatingActionButtonProps } from "@/components/ui/fabTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

/** The main action of a screen, which floats over it. */
export function FloatingActionButton({
	accessibilityLabel,
	icon,
	label,
	onPress,
}: FloatingActionButtonProps) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityLabel={accessibilityLabel ?? label}
			accessibilityRole="button"
			onPress={onPress}
			style={({ pressed }) => [
				styles.button,
				{ backgroundColor: colors.inverseSurface, opacity: pressed ? 0.7 : 1 },
			]}
		>
			<SymbolIcon color={colors.inverseOnSurface} name={icon.name} size={20} />
			<Text style={[styles.label, { color: colors.inverseOnSurface }]}>{label}</Text>
		</Pressable>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 25,
		flexDirection: "row",
		gap: 8,
		height: 50,
		paddingLeft: 18,
		paddingRight: 22,
	},
	label: {
		fontSize: 16,
		fontWeight: "600",
		lineHeight: 21,
	},
})
