import { Pressable, StyleSheet, Text, View } from "react-native"

import type { SegmentedControlProps } from "@/components/ui/segmentedTypes"
import { useMobileColors } from "@/hooks/useMobileColors"
import { GLASS } from "@/theme/glass"

export function SegmentedControl<T extends string>({
	accessibilityLabel,
	onChange,
	options,
	style,
	value,
}: SegmentedControlProps<T>) {
	const { colors } = useMobileColors()
	return (
		<View
			accessibilityLabel={accessibilityLabel}
			accessibilityRole="tablist"
			style={[styles.track, { backgroundColor: colors.fill }, style]}
		>
			{options.map((option) => {
				const selected = option.value === value
				return (
					<Pressable
						accessibilityRole="tab"
						accessibilityState={{ selected }}
						key={option.value}
						onPress={() => onChange(option.value)}
						style={[styles.segment, selected ? GLASS[colors.scheme].segment : null]}
					>
						<Text
							numberOfLines={1}
							style={[
								styles.label,
								{ color: selected ? colors.label : colors.secondaryLabel },
								selected ? styles.selectedLabel : null,
							]}
						>
							{option.label}
						</Text>
					</Pressable>
				)
			})}
		</View>
	)
}

const styles = StyleSheet.create({
	label: {
		fontSize: 14,
		lineHeight: 19,
	},
	segment: {
		alignItems: "center",
		borderRadius: 18,
		flex: 1,
		height: 36,
		justifyContent: "center",
		paddingHorizontal: 8,
	},
	selectedLabel: {
		fontWeight: "600",
	},
	track: {
		borderRadius: 21,
		flexDirection: "row",
		padding: 3,
	},
})
