import { isCustomPropertyColor, type PropertyOption } from "@pitaya/properties"
import { Platform, StyleSheet, Text, View } from "react-native"

import { Avatar } from "@/components/ui/Avatar"
import { StatusPill } from "@/components/ui/StatusPill"
import { firstName, optionTone } from "@/features/database/databaseFormat"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { DatabaseCell, DatabaseDue } from "@/platform/databases"
import type { MobileColors } from "@/theme/themeLook"

const IS_IOS = Platform.OS === "ios"

function dueToneColor(tone: DatabaseDue["tone"], colors: MobileColors): string {
	switch (tone) {
		case "late":
			return colors.destructiveText
		case "soon":
			return colors.tint
		default:
			return colors.secondaryLabel
	}
}

export function OptionPill({ option }: { option: Pick<PropertyOption, "color" | "label"> }) {
	return (
		<StatusPill
			dotColor={isCustomPropertyColor(option.color) ? option.color : undefined}
			label={option.label}
			tone={optionTone(option.color)}
		/>
	)
}

export function PersonLabel({
	name,
	showName = true,
	size = 22,
}: {
	name: string
	showName?: boolean
	size?: 18 | 22 | 24 | 26
}) {
	const { colors } = useMobileColors()
	return (
		<View style={styles.person}>
			<Avatar name={name} size={size} />
			{showName ? (
				<Text numberOfLines={1} style={[styles.cellText, { color: colors.label }]}>
					{firstName(name)}
				</Text>
			) : null}
		</View>
	)
}

export function DueLabel({ due, small = false }: { due: DatabaseDue; small?: boolean }) {
	const { colors } = useMobileColors()
	return (
		<Text
			numberOfLines={1}
			style={[
				small ? styles.smallText : styles.cellText,
				{ color: dueToneColor(due.tone, colors) },
			]}
		>
			{due.label}
		</Text>
	)
}

export function DatabaseCellValue({ cell }: { cell: DatabaseCell }) {
	const { colors } = useMobileColors()
	if (cell === "empty") {
		return <Text style={[styles.cellText, { color: colors.tertiaryLabel }]}>—</Text>
	}
	if ("option" in cell) return <OptionPill option={cell.option} />
	if ("person" in cell) return <PersonLabel name={cell.person} />
	if ("due" in cell) return <DueLabel due={cell.due} />
	const isTags = "tags" in cell
	return (
		<Text
			numberOfLines={1}
			style={[styles.cellText, { color: isTags ? colors.tertiaryLabel : colors.label }]}
		>
			{isTags ? cell.tags : cell.text}
		</Text>
	)
}

const styles = StyleSheet.create({
	cellText: {
		flexShrink: 1,
		fontSize: IS_IOS ? 15 : 14,
		letterSpacing: IS_IOS ? 0 : 0.25,
		lineHeight: 20,
	},
	person: {
		alignItems: "center",
		flexDirection: "row",
		flexShrink: 1,
		gap: 6,
	},
	smallText: {
		fontSize: 13,
		lineHeight: 18,
	},
})
