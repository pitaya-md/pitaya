import { useSyncExternalStore } from "react"
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native"

import { type IconName, SymbolIcon } from "@/components/ui/Symbol"
import { noteSuggestions } from "@/features/workspace/noteSuggestions"
import { workspaceChannel } from "@/features/workspace/workspaceChannel"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { NoteSuggestion } from "../../../modules/pitaya-core"

const ROW_HEIGHT = 44
/** The half row tells that there is more below. */
const SHOWN_ROWS = 3.5

function SuggestionRow({
	onPress,
	suggestion,
}: {
	onPress: () => void
	suggestion: NoteSuggestion
}) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityRole="button"
			android_ripple={{ color: colors.hover }}
			onPress={onPress}
			style={({ pressed }) => [styles.row, pressed && { backgroundColor: colors.hover }]}
		>
			{suggestion.icon ? (
				<SymbolIcon color={colors.secondaryLabel} name={suggestion.icon as IconName} size={20} />
			) : null}
			<Text numberOfLines={1} style={[styles.label, { color: colors.label }]}>
				{suggestion.parts.map((part, index) => (
					<Text key={index} style={part.isMatch && { color: colors.tint, fontWeight: "600" }}>
						{part.text}
					</Text>
				))}
			</Text>
			{suggestion.detail ? (
				<Text
					ellipsizeMode="head"
					numberOfLines={1}
					style={[styles.detail, { color: colors.secondaryLabel }]}
				>
					{suggestion.detail}
				</Text>
			) : null}
		</Pressable>
	)
}

/** What can finish the text that the person types, above the bar of the keyboard. */
export function SuggestionList() {
	const { colors } = useMobileColors()
	const suggestions = useSyncExternalStore(noteSuggestions.subscribe, noteSuggestions.getShown)
	if (suggestions.length === 0) return null
	return (
		<View style={[styles.surface, { backgroundColor: colors.secondaryBackground }]}>
			<ScrollView keyboardShouldPersistTaps="always" style={styles.list}>
				{suggestions.map((suggestion, index) => (
					<SuggestionRow
						key={index}
						onPress={() => workspaceChannel.chooseSuggestion(suggestion)}
						suggestion={suggestion}
					/>
				))}
			</ScrollView>
		</View>
	)
}

const styles = StyleSheet.create({
	detail: {
		flexShrink: 1,
		fontSize: 13,
		marginLeft: "auto",
		maxWidth: "45%",
	},
	label: {
		flexShrink: 1,
		fontSize: 16,
	},
	list: {
		maxHeight: ROW_HEIGHT * SHOWN_ROWS,
	},
	row: {
		alignItems: "center",
		flexDirection: "row",
		gap: 12,
		height: ROW_HEIGHT,
		paddingHorizontal: 16,
	},
	surface: {
		borderRadius: 20,
		elevation: 3,
		marginHorizontal: 16,
		overflow: "hidden",
	},
})
