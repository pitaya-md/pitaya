import { Pressable, StyleSheet, Text } from "react-native"

import type { FloatingActionButtonProps } from "@/components/ui/fabTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"
import { GLASS } from "@/theme/glass"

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
				GLASS[colors.scheme].control,
				{ opacity: pressed ? 0.7 : 1 },
			]}
		>
			<SymbolIcon color={colors.label} name={icon.name} size={22} />
			<Text style={[styles.label, { color: colors.label }]}>{label}</Text>
		</Pressable>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 26,
		flexDirection: "row",
		gap: 10,
		height: 52,
		paddingLeft: 18,
		paddingRight: 22,
	},
	label: {
		fontSize: 16,
		fontWeight: "600",
		lineHeight: 21,
	},
})
