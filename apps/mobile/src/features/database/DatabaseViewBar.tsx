import { ScrollView, StyleSheet } from "react-native"

import { FilterChip } from "@/components/ui/FilterChip"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { triggerSelectionHaptic } from "@/utils/haptics"

/** The views of the database, when there is more than one to choose from. */
export function DatabaseViewBar({ database }: { database: OpenDatabase }) {
	const { view: current, views } = database.page
	if (views.length < 2) return null

	return (
		<ScrollView
			accessibilityLabel="Views"
			contentContainerStyle={styles.chips}
			horizontal
			showsHorizontalScrollIndicator={false}
		>
			{views.map((view) => (
				<FilterChip
					key={view.id}
					label={view.name}
					onPress={() => {
						triggerSelectionHaptic()
						database.selectView(view.id)
					}}
					selected={view.id === current.id}
				/>
			))}
		</ScrollView>
	)
}

const styles = StyleSheet.create({
	chips: {
		gap: 8,
		paddingBottom: 8,
		paddingHorizontal: 16,
		paddingTop: 4,
	},
})
