import { useMemo, useSyncExternalStore } from "react"
import { SectionList, StyleSheet, Text } from "react-native"

import { commandRegistry } from "@/commands"
import type { CommandEntry } from "@/commands/types"
import { EmptyState } from "@/components/ui/EmptyState"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { ListCell, listCellStyles, ListSectionHeader } from "@/features/search/ListCell"
import { matchActions, runAction } from "@/features/search/searchActions"
import { useMobileColors } from "@/hooks/useMobileColors"

const subscribe = (listener: () => void) => commandRegistry.subscribe(listener)
const getSnapshot = () => commandRegistry.getSnapshot()

export function useMatchingActions(query: string): CommandEntry[] {
	const { commands } = useSyncExternalStore(subscribe, getSnapshot, getSnapshot)
	return useMemo(() => matchActions(commands, query), [commands, query])
}

export function ActionRow({
	action,
	first,
	last,
	query,
	showsCategory = false,
}: {
	action: CommandEntry
	first: boolean
	last: boolean
	query: string
	showsCategory?: boolean
}) {
	const { colors } = useMobileColors()
	return (
		<ListCell first={first} last={last} onPress={() => runAction(action, query)}>
			<Text
				numberOfLines={1}
				style={[listCellStyles.title, styles.label, { color: colors.label }]}
			>
				{action.label}
			</Text>
			{showsCategory ? (
				<Text style={[listCellStyles.value, { color: colors.secondaryLabel }]}>
					{action.category}
				</Text>
			) : null}
		</ListCell>
	)
}

export function ActionResults({ query }: { query: string }) {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const actions = useMatchingActions(query)
	const sections = useMemo(() => {
		const byCategory = new Map<string, CommandEntry[]>()
		for (const action of actions) {
			const category = byCategory.get(action.category)
			if (category) category.push(action)
			else byCategory.set(action.category, [action])
		}
		return [...byCategory].map(([title, data]) => ({ data, title }))
	}, [actions])
	return (
		<SectionList
			contentContainerStyle={{ paddingBottom: tabBarSpace + 32 }}
			contentInsetAdjustmentBehavior="automatic"
			keyboardDismissMode="on-drag"
			keyboardShouldPersistTaps="handled"
			keyExtractor={(action) => action.id}
			ListEmptyComponent={
				<EmptyState icon={{ name: "command", sf: "terminal" }} title="No matching actions" />
			}
			renderItem={({ index, item, section }) => (
				<ActionRow
					action={item}
					first={index === 0}
					last={index === section.data.length - 1}
					query={query}
				/>
			)}
			renderSectionHeader={({ section }) => <ListSectionHeader>{section.title}</ListSectionHeader>}
			sections={sections}
			stickySectionHeadersEnabled={false}
			style={{ backgroundColor: colors.groupedBackground }}
		/>
	)
}

const styles = StyleSheet.create({
	label: {
		flex: 1,
	},
})
