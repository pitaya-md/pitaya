import { Pressable, StyleSheet, View } from "react-native"

import { SymbolIcon, type SymbolName } from "@/components/ui/Symbol"
import { HIDE_KEYBOARD_ICON, MORE_ICON } from "@/features/note/keyboardToolbarItems"
import type { KeyboardToolbarProps } from "@/features/note/noteChromeTypes"
import { useMobileColors } from "@/hooks/useMobileColors"

function ToolbarButton({
	icon,
	isExpanded,
	label,
	onPress,
}: {
	icon: SymbolName
	isExpanded?: boolean
	label: string
	onPress: () => void
}) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityLabel={label}
			accessibilityRole="button"
			accessibilityState={{ expanded: isExpanded }}
			android_ripple={{ borderless: true, color: colors.hover }}
			onPress={onPress}
			style={styles.button}
		>
			<SymbolIcon color={colors.label} name={icon.name} size={22} />
		</Pressable>
	)
}

export function KeyboardToolbar({
	actions,
	isMenuOpen,
	onHideKeyboard,
	onToggleMenu,
}: KeyboardToolbarProps) {
	const { glass } = useMobileColors()
	return (
		<View pointerEvents="box-none" style={styles.row}>
			<View style={[styles.surface, glass.control]}>
				{actions.map((action) => (
					<ToolbarButton
						icon={action.icon}
						key={action.key}
						label={action.label}
						onPress={action.onPress}
					/>
				))}
				<ToolbarButton
					icon={MORE_ICON}
					isExpanded={isMenuOpen}
					label="More formatting"
					onPress={onToggleMenu}
				/>
			</View>
			<View style={[styles.hide, glass.control]}>
				<ToolbarButton icon={HIDE_KEYBOARD_ICON} label="Hide keyboard" onPress={onHideKeyboard} />
			</View>
		</View>
	)
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		height: 44,
		justifyContent: "center",
		width: 40,
	},
	hide: {
		borderRadius: 22,
		paddingHorizontal: 2,
	},
	row: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		justifyContent: "space-between",
		marginBottom: 8,
		marginHorizontal: 16,
		marginTop: 6,
	},
	surface: {
		alignItems: "center",
		borderRadius: 22,
		flexDirection: "row",
		paddingHorizontal: 4,
	},
})
