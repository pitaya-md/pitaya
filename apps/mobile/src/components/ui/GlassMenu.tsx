import { Fragment, useState } from "react"
import {
	Modal,
	Pressable,
	ScrollView,
	StyleSheet,
	Text,
	useWindowDimensions,
	View,
} from "react-native"
import Animated, { FadeOut, Keyframe } from "react-native-reanimated"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"
import { GLASS } from "@/theme/glass"

export interface MenuAnchor {
	x: number
	y: number
	width: number
	height: number
}

const MENU_WIDTH = 268
const EDGE = 12
const GAP = 8

const appear = new Keyframe({
	from: { opacity: 0, transform: [{ scale: 0.92 }] },
	to: { opacity: 1, transform: [{ scale: 1 }] },
}).duration(160)

function MenuRow({ item, onClose }: { item: MenuItem; onClose: () => void }) {
	const { colors } = useMobileColors()
	const color = item.destructive ? colors.destructiveText : colors.label
	return (
		<Pressable
			accessibilityRole="menuitem"
			accessibilityState={{ checked: item.checked, disabled: item.disabled }}
			disabled={item.disabled}
			onPress={() => {
				onClose()
				item.onPress()
			}}
			style={({ pressed }) => [
				styles.row,
				{ backgroundColor: pressed ? colors.hover : undefined, opacity: item.disabled ? 0.4 : 1 },
			]}
		>
			{item.icon ? (
				<SymbolIcon
					color={item.destructive ? color : colors.secondaryLabel}
					name={item.icon.name}
					size={22}
				/>
			) : null}
			<View style={styles.label}>
				<Text style={[styles.title, { color }]}>{item.label}</Text>
				{item.subtitle ? (
					<Text style={[styles.subtitle, { color: colors.tertiaryLabel }]}>{item.subtitle}</Text>
				) : null}
			</View>
			{item.checked ? <SymbolIcon color={colors.tint} name="check" size={20} /> : null}
		</Pressable>
	)
}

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
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const window = useWindowDimensions()
	const [height, setHeight] = useState(0)

	const top = insets.top + EDGE
	const bottom = window.height - insets.bottom - EDGE
	const below = anchor.y + anchor.height + GAP
	const opensBelow = below + height <= bottom || anchor.y - top < bottom - below
	const alignsRight = anchor.x + anchor.width / 2 > window.width / 2
	const wantedLeft = alignsRight ? anchor.x + anchor.width - MENU_WIDTH : anchor.x
	const left = Math.min(Math.max(wantedLeft, EDGE), window.width - MENU_WIDTH - EDGE)
	const maxHeight = opensBelow ? bottom - below : anchor.y - GAP - top

	return (
		<Modal
			animationType="none"
			navigationBarTranslucent
			onRequestClose={onClose}
			statusBarTranslucent
			transparent
			visible
		>
			<Pressable accessibilityLabel="Close menu" onPress={onClose} style={StyleSheet.absoluteFill} />
			<Animated.View
				accessibilityViewIsModal
				entering={appear}
				exiting={FadeOut.duration(100)}
				onLayout={({ nativeEvent }) => setHeight(nativeEvent.layout.height)}
				style={[
					styles.menu,
					GLASS[colors.scheme].menu,
					opensBelow ? { top: below } : { bottom: window.height - anchor.y + GAP },
					{
						left,
						maxHeight,
						transformOrigin: `${alignsRight ? "right" : "left"} ${opensBelow ? "top" : "bottom"}`,
					},
				]}
			>
				<ScrollView bounces={false} contentContainerStyle={styles.items}>
					{header ? (
						<Text style={[styles.header, { color: colors.tertiaryLabel }]}>{header}</Text>
					) : null}
					{groups
						.filter((group) => group.length > 0)
						.map((group, index) => (
							<Fragment key={group[0].key}>
								{index > 0 ? (
									<View style={[styles.divider, { backgroundColor: colors.separator }]} />
								) : null}
								{group.map((item) => (
									<MenuRow item={item} key={item.key} onClose={onClose} />
								))}
							</Fragment>
						))}
				</ScrollView>
			</Animated.View>
		</Modal>
	)
}

const styles = StyleSheet.create({
	divider: {
		height: 1,
		marginHorizontal: 20,
		marginVertical: 8,
	},
	header: {
		fontSize: 14,
		lineHeight: 20,
		paddingHorizontal: 20,
		paddingVertical: 6,
	},
	items: {
		paddingVertical: 9,
	},
	label: {
		flex: 1,
	},
	menu: {
		borderRadius: 26,
		position: "absolute",
		width: MENU_WIDTH,
	},
	row: {
		alignItems: "center",
		flexDirection: "row",
		gap: 14,
		minHeight: 46,
		paddingHorizontal: 20,
		paddingVertical: 8,
	},
	subtitle: {
		fontSize: 14,
		lineHeight: 18,
	},
	title: {
		fontSize: 17,
		letterSpacing: -0.2,
		lineHeight: 23,
	},
})
