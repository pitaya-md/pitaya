import { StyleSheet, Text, View } from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

export function ViewOnlySign() {
	const { colors } = useMobileColors()
	return (
		<View style={styles.row}>
			<SymbolIcon color={colors.secondaryLabel} name="lock" size={16} />
			<Text style={[styles.text, { color: colors.secondaryLabel }]}>
				You can only view this note. Someone who manages the vault can let you edit it.
			</Text>
		</View>
	)
}

const styles = StyleSheet.create({
	row: {
		alignItems: "center",
		flexDirection: "row",
		gap: 6,
		paddingBottom: 8,
		paddingHorizontal: 16,
	},
	text: {
		flexShrink: 1,
		fontSize: 13,
		lineHeight: 18,
	},
})
