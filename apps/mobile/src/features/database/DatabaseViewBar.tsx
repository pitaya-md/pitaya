import { ScrollView, StyleSheet } from "react-native"

import { FilterChip } from "@/components/ui/FilterChip"
import type { DatabaseViewModel } from "@/features/database/useDatabaseView"
import { triggerSelectionHaptic } from "@/utils/haptics"

/** The views of the database, when there is more than one to choose from. */
export function DatabaseViewBar({ model }: { model: DatabaseViewModel }) {
	const views = model.config?.views ?? []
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
						model.selectView(view.id)
					}}
					selected={view.id === model.activeView?.id}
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
