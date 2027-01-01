import { Pressable, StyleSheet, Text } from "react-native"

import { SCROLLED_PRESS } from "@/components/ui/scrolledBy"

/** The emoji of a note, above its title. */
export function NoteIcon({ icon, onPress }: { icon: string; onPress?: () => void }) {
	return (
		<Pressable
			accessibilityHint={onPress ? "Changes the icon" : undefined}
			accessibilityLabel={`Icon, ${icon}`}
			accessibilityRole={onPress ? "button" : "image"}
			disabled={!onPress}
			onPress={onPress}
			pressRetentionOffset={SCROLLED_PRESS}
			style={({ pressed }) => [styles.button, pressed ? styles.pressed : null]}
		>
			<Text allowFontScaling={false} style={styles.icon}>
				{icon}
			</Text>
		</Pressable>
	)
}

const styles = StyleSheet.create({
	button: {
		alignSelf: "flex-start",
		marginHorizontal: 16,
		marginTop: 8,
	},
	icon: {
		fontSize: 42,
		lineHeight: 52,
	},
	pressed: {
		opacity: 0.5,
	},
})
