import { StyleSheet, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { RoundMenuButton } from "@/components/ui/RoundMenuButton"
import type { NoteBottomMenuProps } from "@/features/note/noteChromeTypes"
import { NOTE_BOTTOM_MENU_ICON } from "@/features/note/noteMenu"

export function NoteBottomMenu({ groups }: NoteBottomMenuProps) {
	const insets = useSafeAreaInsets()
	return (
		<View
			pointerEvents="box-none"
			style={[styles.row, { paddingBottom: Math.max(insets.bottom, 16) }]}
		>
			<RoundMenuButton
				accessibilityLabel="Note actions"
				groups={groups}
				icon={NOTE_BOTTOM_MENU_ICON.name}
			/>
		</View>
	)
}

const styles = StyleSheet.create({
	row: {
		alignItems: "flex-end",
		paddingHorizontal: 18,
		paddingTop: 8,
	},
})
