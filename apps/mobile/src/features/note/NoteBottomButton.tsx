import { StyleSheet } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { RoundButton } from "@/components/ui/RoundButton"
import { QuietControl } from "@/features/note/QuietControl"

/** Opens the headings and backlinks, to move in the open note and from it. */
export function NoteBottomButton({ isShown, onPress }: { isShown: boolean; onPress: () => void }) {
	const insets = useSafeAreaInsets()
	return (
		<QuietControl
			edge="bottom"
			isShown={isShown}
			style={[styles.row, { paddingBottom: Math.max(insets.bottom, 16) }]}
		>
			<RoundButton accessibilityLabel="Outline and backlinks" icon="list-tree" onPress={onPress} />
		</QuietControl>
	)
}

const styles = StyleSheet.create({
	row: {
		alignItems: "flex-end",
		paddingHorizontal: 18,
		paddingTop: 8,
	},
})
