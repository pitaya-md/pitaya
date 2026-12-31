import { Pressable, StyleSheet, Text } from "react-native"

import type { HeaderIconButtonProps } from "@/components/ui/headerIconButtonTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

export function HeaderIconButton({
	accessibilityLabel,
	badge,
	icon,
	onPress,
	prominent = false,
}: HeaderIconButtonProps) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityLabel={accessibilityLabel}
			accessibilityRole="button"
			hitSlop={4}
			onPress={onPress}
			style={({ pressed }) => [
				styles.button,
				{
					backgroundColor: prominent ? colors.tintFill : colors.glass,
					borderColor: prominent ? "transparent" : colors.glassEdge,
					borderWidth: StyleSheet.hairlineWidth,
					opacity: pressed ? 0.6 : 1,
				},
			]}
		>
			<SymbolIcon color={prominent ? colors.onTint : colors.label} name={icon.name} size={20} />
			{badge ? (
				<Text style={[styles.badge, { backgroundColor: colors.destructive, color: colors.onTint }]}>
					{badge}
				</Text>
			) : null}
		</Pressable>
	)
}

const styles = StyleSheet.create({
	badge: {
		borderRadius: 8,
		fontSize: 11,
		fontWeight: "600",
		lineHeight: 16,
		minWidth: 16,
		overflow: "hidden",
		paddingHorizontal: 4,
		position: "absolute",
		right: 6,
		textAlign: "center",
		top: 6,
	},
	button: {
		alignItems: "center",
		borderRadius: 999,
		height: 44,
		justifyContent: "center",
		width: 44,
	},
})
