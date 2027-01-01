import type { VaultTag } from "@pitaya/platform"
import { Platform, Pressable, ScrollView, StyleSheet, Text, View } from "react-native"

import { Badge } from "@/components/ui/Badge"
import { GroupedList, GroupedRow, GroupedSectionHeader } from "@/components/ui/GroupedList"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { openNote } from "@/features/navigation/routes"
import { NoteMatchRow } from "@/features/search/NoteMatchRow"
import { useRecentSearches } from "@/features/search/recentSearches"
import { ACTIONS_PREFIX } from "@/features/search/searchActions"
import {
	formatFilter,
	parseQueryState,
	type SearchQueryState,
} from "@/features/search/searchQuery"
import { useNoteTitleMatches } from "@/features/search/useNoteTitleMatches"
import { useMobileColors } from "@/hooks/useMobileColors"

const ICON_SIZE = Platform.OS === "ios" ? 18 : 22
const RECENT_SEARCHES = 4
const RECENT_NOTES = 5
const TAGS = 12

function RecentSearchRow({ onPress, raw }: { onPress: () => void; raw: string }) {
	const { colors } = useMobileColors()
	const { filters, text } = parseQueryState(raw)
	return (
		<GroupedRow
			leading={<SymbolIcon color={colors.secondaryLabel} name="history" size={ICON_SIZE} />}
			onPress={onPress}
			title={text || raw}
			trailing={
				filters.length > 0 ? (
					<View style={styles.recentFilters}>
						{filters.map((filter) => (
							<Badge key={formatFilter(filter)} label={formatFilter(filter)} />
						))}
					</View>
				) : null
			}
		/>
	)
}

/** What search shows before the first letter. */
export function SearchStart({
	onApplyQuery,
	tags,
	vaultName,
}: {
	onApplyQuery: (state: SearchQueryState) => void
	tags: readonly VaultTag[]
	vaultName: string
}) {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const recentSearches = useRecentSearches()
	const { notes } = useNoteTitleMatches("", RECENT_NOTES)
	return (
		<ScrollView
			contentContainerStyle={{ paddingBottom: tabBarSpace + 32 }}
			contentInsetAdjustmentBehavior="automatic"
			keyboardDismissMode="on-drag"
			keyboardShouldPersistTaps="handled"
			style={{ backgroundColor: colors.groupedBackground }}
		>
			{recentSearches.length > 0 ? (
				<>
					<GroupedSectionHeader>Recent searches</GroupedSectionHeader>
					<GroupedList>
						{recentSearches.slice(0, RECENT_SEARCHES).map((raw) => (
							<RecentSearchRow
								key={raw}
								onPress={() => onApplyQuery(parseQueryState(raw))}
								raw={raw}
							/>
						))}
					</GroupedList>
				</>
			) : null}
			{notes.length > 0 ? (
				<>
					<GroupedSectionHeader>Opened recently</GroupedSectionHeader>
					{notes.map((note, index) => (
						<NoteMatchRow
							first={index === 0}
							key={note.id}
							last={index === notes.length - 1}
							note={note}
							onPress={() => openNote(note.filePath)}
							query=""
							vaultName={vaultName}
						/>
					))}
				</>
			) : null}
			{tags.length > 0 ? (
				<>
					<GroupedSectionHeader>Tags</GroupedSectionHeader>
					<View style={styles.tags}>
						{tags.slice(0, TAGS).map(({ tag }) => (
							<Pressable
								accessibilityRole="button"
								hitSlop={{ bottom: 4, top: 4 }}
								key={tag}
								onPress={() =>
									onApplyQuery({ filters: [{ key: "tag", value: tag }], text: "" })
								}
								style={({ pressed }) => [
									styles.tag,
									{ backgroundColor: colors.cell, opacity: pressed ? 0.6 : 1 },
								]}
							>
								<Text style={[styles.tagLabel, { color: colors.label }]}>{`#${tag}`}</Text>
							</Pressable>
						))}
					</View>
				</>
			) : null}
			<View style={styles.actions}>
				<GroupedList>
					<GroupedRow
						chevron
						leading={<SymbolIcon color={colors.secondaryLabel} name="command" size={ICON_SIZE} />}
						onPress={() => onApplyQuery({ filters: [], text: ACTIONS_PREFIX })}
						title="All actions"
					/>
				</GroupedList>
			</View>
		</ScrollView>
	)
}

const styles = StyleSheet.create({
	actions: {
		marginTop: 24,
	},
	recentFilters: {
		flexDirection: "row",
		gap: 6,
	},
	tag: {
		borderRadius: 18,
		justifyContent: "center",
		minHeight: 36,
		paddingHorizontal: 14,
	},
	tagLabel: {
		fontSize: 15,
		lineHeight: 20,
	},
	tags: {
		flexDirection: "row",
		flexWrap: "wrap",
		gap: 8,
		marginHorizontal: 16,
	},
})
