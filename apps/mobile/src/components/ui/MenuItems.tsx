import { Fragment } from "react"
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native"

import type { MenuGroup, MenuItem } from "@/components/ui/menuTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

export const MENU_WIDTH = 268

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

/** What is in a menu of Android. It scrolls when its surface has too little room. */
export function MenuItems({
	groups,
	header,
	onClose,
}: {
	groups: MenuGroup[]
	header?: string
	onClose: () => void
}) {
	const { colors } = useMobileColors()
	return (
		<ScrollView
			bounces={false}
			contentContainerStyle={styles.items}
			keyboardShouldPersistTaps="always"
		>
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
