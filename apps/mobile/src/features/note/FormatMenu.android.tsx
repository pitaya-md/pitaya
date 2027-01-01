import { useEffect, useEffectEvent } from "react"
import { BackHandler, Pressable, StyleSheet, View } from "react-native"

import { MENU_WIDTH, MenuItems } from "@/components/ui/MenuItems"
import type { FormatMenuProps } from "@/features/note/noteChromeTypes"
import { useMobileColors } from "@/hooks/useMobileColors"

/**
 * The menu of the bar above the keyboard, which fills what the bar leaves of the note. It is no window
 * of its own, because Android closes the keyboard for another window and the bar would move away.
 */
export function FormatMenu({ groups, onClose }: FormatMenuProps) {
	const { glass } = useMobileColors()
	const close = useEffectEvent(onClose)
	useEffect(() => {
		const back = BackHandler.addEventListener("hardwareBackPress", () => {
			close()
			return true
		})
		return () => back.remove()
	}, [])
	return (
		<View style={styles.room}>
			<Pressable
				accessibilityLabel="Close menu"
				onPress={onClose}
				style={StyleSheet.absoluteFill}
			/>
			<View style={[styles.menu, glass.menu]}>
				<MenuItems groups={groups} onClose={onClose} />
			</View>
		</View>
	)
}

const styles = StyleSheet.create({
	menu: {
		borderRadius: 26,
		flexShrink: 1,
		width: MENU_WIDTH,
	},
	room: {
		alignItems: "flex-end",
		flex: 1,
		justifyContent: "flex-end",
		paddingRight: 68,
		paddingTop: 8,
	},
})
