import { StyleSheet, Text } from "react-native"

import { useHeaderButtonGlass } from "@/components/ui/HeaderActions"
import { MenuTrigger } from "@/components/ui/MenuTrigger"
import type { NativeMenuProps } from "@/components/ui/menuTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

export function NativeMenu({
	accessibilityLabel,
	anchorStyle = "glass",
	groups,
	header,
	icon,
	onOpenChange,
	title,
}: NativeMenuProps) {
	const { colors } = useMobileColors()
	const glass = useHeaderButtonGlass()
	return (
		<MenuTrigger
			accessibilityLabel={accessibilityLabel}
			groups={groups}
			header={header}
			onOpenChange={onOpenChange}
			style={[styles.button, anchorStyle === "glass" ? glass : null]}
		>
			{icon ? (
				<SymbolIcon color={colors.label} name={icon.name} size={22} />
			) : (
				<Text style={[styles.title, { color: colors.label }]}>{title}</Text>
			)}
		</MenuTrigger>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 22,
		height: 44,
		justifyContent: "center",
		minWidth: 44,
	},
	title: {
		fontSize: 16,
		fontWeight: "600",
		lineHeight: 21,
		paddingHorizontal: 12,
	},
})
