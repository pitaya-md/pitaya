import { Pressable, StyleSheet, Text } from "react-native"

import { useHeaderButtonGlass } from "@/components/ui/HeaderActions"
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
	const glass = useHeaderButtonGlass()
	return (
		<Pressable
			accessibilityLabel={accessibilityLabel}
			accessibilityRole="button"
			onPress={onPress}
			style={({ pressed }) => [
				styles.button,
				glass,
				prominent ? { backgroundColor: colors.tintFill, experimental_backgroundImage: "none" } : null,
				{ opacity: pressed ? 0.5 : 1 },
			]}
		>
			<SymbolIcon color={prominent ? colors.onTint : colors.label} name={icon.name} size={22} />
			{badge ? (
				<Text
					style={[styles.badge, { backgroundColor: colors.destructive, color: colors.onDestructive }]}
				>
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
		right: 4,
		textAlign: "center",
		top: 4,
	},
	button: {
		alignItems: "center",
		borderRadius: 22,
		height: 44,
		justifyContent: "center",
		width: 44,
	},
})
