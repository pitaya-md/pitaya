import { StyleSheet, View } from "react-native"

import { RoundMenuButton } from "@/components/ui/RoundMenuButton"
import type { DatabaseFabMenuProps } from "@/features/database/DatabaseFabMenu"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"

export function DatabaseFabMenu({ groups }: DatabaseFabMenuProps) {
	const tabBarSpace = useTabBarSpace()
	return (
		<View pointerEvents="box-none" style={[styles.anchor, { bottom: tabBarSpace + 16 }]}>
			<RoundMenuButton accessibilityLabel="New" groups={groups} icon="plus" />
		</View>
	)
}

const styles = StyleSheet.create({
	anchor: {
		position: "absolute",
		right: 18,
	},
})
