import { useState } from "react"
import { Modal, Pressable, StyleSheet, useWindowDimensions, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { MENU_WIDTH, MenuItems } from "@/components/ui/MenuItems"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { useMobileColors } from "@/hooks/useMobileColors"

export interface MenuAnchor {
	x: number
	y: number
	width: number
	height: number
}

const EDGE = 12
const GAP = 8

export function GlassMenu({
	anchor,
	groups,
	header,
	onClose,
}: {
	anchor: MenuAnchor
	groups: MenuGroup[]
	header?: string
	onClose: () => void
}) {
	const { glass } = useMobileColors()
	const insets = useSafeAreaInsets()
	const window = useWindowDimensions()
	const [height, setHeight] = useState(0)
	/** On Android the window of the app is told without the bars of the system, which the menu covers. */
	const [screenHeight, setScreenHeight] = useState(window.height)

	const top = insets.top + EDGE
	const bottom = screenHeight - insets.bottom - EDGE
	const below = anchor.y + anchor.height + GAP
	const opensBelow = below + height <= bottom || anchor.y - top < bottom - below
	const alignsRight = anchor.x + anchor.width / 2 > window.width / 2
	const wantedLeft = alignsRight ? anchor.x + anchor.width - MENU_WIDTH : anchor.x
	const left = Math.min(Math.max(wantedLeft, EDGE), window.width - MENU_WIDTH - EDGE)
	const maxHeight = opensBelow ? bottom - below : anchor.y - GAP - top

	return (
		<Modal
			animationType="fade"
			navigationBarTranslucent
			onRequestClose={onClose}
			statusBarTranslucent
			transparent
			visible
		>
			<Pressable
				accessibilityLabel="Close menu"
				onLayout={({ nativeEvent }) => setScreenHeight(nativeEvent.layout.height)}
				onPress={onClose}
				style={StyleSheet.absoluteFill}
			/>
			<View
				accessibilityViewIsModal
				onLayout={({ nativeEvent }) => setHeight(nativeEvent.layout.height)}
				style={[
					styles.menu,
					glass.menu,
					opensBelow ? { top: below } : { bottom: screenHeight - anchor.y + GAP },
					{ left, maxHeight },
				]}
			>
				<MenuItems groups={groups} header={header} onClose={onClose} />
			</View>
		</Modal>
	)
}

const styles = StyleSheet.create({
	menu: {
		borderRadius: 26,
		position: "absolute",
		width: MENU_WIDTH,
	},
})
