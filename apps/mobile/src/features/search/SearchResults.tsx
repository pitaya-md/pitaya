import { getErrorMessage, joinPath, type TagEntry, useVaultStore } from "@pitaya/core"
import type { FileEntry } from "@pitaya/platform"
import { type SearchResult, useSearchStore } from "@pitaya/search"
import type { ReactNode } from "react"
import { ActivityIndicator, FlatList, Pressable, StyleSheet, Text, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { GroupedList, GroupedRow, GroupedSectionHeader } from "@/components/ui/GroupedList"
import { SymbolIcon } from "@/components/ui/Symbol"
import { toast } from "@/features/feedback/useToast"
import { openNote, openTagPage } from "@/features/navigation/routes"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import { ActionRow, useMatchingActions } from "@/features/search/ActionResults"
import { NoteMatchRow } from "@/features/search/NoteMatchRow"
import { formatFilter, type SearchFilter } from "@/features/search/searchQuery"
import { TextMatchGroup } from "@/features/search/TextMatchGroup"
import { useNoteTitleMatches } from "@/features/search/useNoteTitleMatches"
import { useMobileColors } from "@/hooks/useMobileColors"

const NOTES = 6
const TAGS = 3
const ACTIONS = 3
const ACTIONS_FROM_LENGTH = 2
const NO_RESULTS: SearchResult[] = []

function FilterChips({
	filters,
	onRemove,
}: {
	filters: readonly SearchFilter[]
	onRemove: (filter: SearchFilter) => void
}) {
	const { colors } = useMobileColors()
	return (
		<View style={styles.chips}>
			{filters.map((filter) => {
				const label = filter.key === "tag" ? `#${filter.value}` : filter.value
				return (
					<Pressable
						accessibilityLabel={`Remove filter ${label}`}
						accessibilityRole="button"
						hitSlop={{ bottom: 4, top: 4 }}
						key={formatFilter(filter)}
						onPress={() => onRemove(filter)}
						style={[styles.chip, { backgroundColor: colors.accentSubtle }]}
					>
						<Text style={[styles.chipLabel, { color: colors.tint }]}>{label}</Text>
						<SymbolIcon color={colors.tint} name="close" size={14} />
					</Pressable>
				)
			})}
		</View>
	)
}

/** Many disks take two names that differ only in case for the same file. */
function hasNote(files: readonly FileEntry[], parentPath: string, title: string): boolean {
	const wanted = joinPath(parentPath, `${title}.md`).toLowerCase()
	return files.some((file) => file.path.toLowerCase() === wanted)
}

function Section({ children, title }: { children: ReactNode; title: string }) {
	return (
		<>
			<GroupedSectionHeader>{title}</GroupedSectionHeader>
			{children}
		</>
	)
}

export function SearchResults({
	filters,
	onRemoveFilter,
	raw,
	tags,
	text,
	vaultName,
}: {
	filters: readonly SearchFilter[]
	onRemoveFilter: (filter: SearchFilter) => void
	/** The whole query, with its filters. */
	raw: string
	tags: readonly TagEntry[]
	text: string
	vaultName: string
}) {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const files = useVaultStore((state) => state.files)
	const storeQuery = useSearchStore((state) => state.query)
	const storeResults = useSearchStore((state) => state.results)
	const indexing = useSearchStore((state) => state.indexing)
	const title = text.trim()
	const needle = title.toLowerCase()
	const titleMatches = useNoteTitleMatches(title, NOTES, filters)
	const matchingActions = useMatchingActions(title)

	const notes = title ? titleMatches.notes : []
	const showsActions = needle.length >= ACTIONS_FROM_LENGTH && filters.length === 0
	const actions = showsActions ? matchingActions.slice(0, ACTIONS) : []
	const matchingTags =
		needle && filters.length === 0
			? tags.filter(({ tag }) => tag.toLowerCase().includes(needle.replace(/^#/, ""))).slice(0, TAGS)
			: []
	const settled = storeQuery === raw && !indexing && !titleMatches.pending
	const results = storeQuery === raw ? storeResults : NO_RESULTS
	const inText = title ? results.filter((result) => result.snippets.length > 0) : results
	const folder = filters.find((filter) => filter.key === "path")?.value
	const newNoteParent = folder ? joinPath(vaultPath, folder) : vaultPath
	const onlyInFolder = filters.every((filter) => filter.key === "path")
	const canCreate =
		title !== "" &&
		settled &&
		onlyInFolder &&
		!notes.some((note) => note.title.toLowerCase() === needle) &&
		!hasNote(files, newNoteParent, title)
	const hasMatches = notes.length + actions.length + matchingTags.length + inText.length > 0

	const remember = () => useSearchStore.getState().addRecentQuery(raw)

	const create = async () => {
		try {
			openNote(await useVaultStore.getState().createFile(newNoteParent, title))
		} catch (error) {
			toast(getErrorMessage(error))
		}
	}

	return (
		<FlatList
			contentContainerStyle={{ paddingBottom: tabBarSpace + 32 }}
			contentInsetAdjustmentBehavior="automatic"
			data={inText}
			keyboardDismissMode="on-drag"
			keyboardShouldPersistTaps="handled"
			keyExtractor={(result) => result.id}
			ListEmptyComponent={
				settled ? (
					hasMatches ? undefined : (
						<EmptyState
							description={filters.length > 0 ? "Try another word or remove a filter." : undefined}
							icon={{ name: "search", sf: "magnifyingglass" }}
							title={title ? `No results for “${title}”` : "No results"}
						/>
					)
				) : (
					<ActivityIndicator
						accessibilityLabel={indexing ? "Reading the vault" : "Searching"}
						color={colors.tint}
						style={styles.loading}
					/>
				)
			}
			ListHeaderComponent={
				<>
					{filters.length > 0 ? (
						<FilterChips filters={filters} onRemove={onRemoveFilter} />
					) : null}
					{notes.length > 0 ? (
						<Section title="Notes">
							{notes.map((note, index) => (
								<NoteMatchRow
									first={index === 0}
									key={note.id}
									last={index === notes.length - 1}
									note={note}
									onPress={() => {
										remember()
										openNote(note.filePath)
									}}
									query={title}
									vaultName={vaultName}
								/>
							))}
						</Section>
					) : null}
					{matchingTags.length > 0 ? (
						<Section title="Tags">
							<GroupedList>
								{matchingTags.map(({ filePaths, tag }) => (
									<GroupedRow
										key={tag}
										leading={
											<SymbolIcon color={colors.secondaryLabel} name="hash" size={20} />
										}
										onPress={() => openTagPage(tag)}
										title={tag}
										value={String(filePaths.length)}
									/>
								))}
							</GroupedList>
						</Section>
					) : null}
					{actions.length > 0 ? (
						<Section title="Actions">
							{actions.map((action, index) => (
								<ActionRow
									action={action}
									first={index === 0}
									key={action.id}
									last={index === actions.length - 1}
									query={title}
									showsCategory
								/>
							))}
						</Section>
					) : null}
					{canCreate ? (
						<View style={styles.create}>
							<GroupedList>
								<GroupedRow
									leading={<SymbolIcon color={colors.tint} name="plus" size={20} />}
									onPress={() => void create()}
									tint
									title={`Create “${title}”`}
								/>
							</GroupedList>
						</View>
					) : null}
					{inText.length > 0 ? (
						<GroupedSectionHeader>{title ? "In the text" : "Notes"}</GroupedSectionHeader>
					) : null}
				</>
			}
			renderItem={({ item }) => (
				<TextMatchGroup
					onOpen={(matchIndex) => {
						const filePath = joinPath(vaultPath, item.id)
						remember()
						useSearchStore.getState().setNoteHighlight({ filePath, matchIndex, query: raw })
						openNote(filePath)
					}}
					result={item}
					vaultName={vaultName}
				/>
			)}
			style={{ backgroundColor: colors.groupedBackground }}
		/>
	)
}

const styles = StyleSheet.create({
	chip: {
		alignItems: "center",
		borderRadius: 18,
		flexDirection: "row",
		gap: 6,
		minHeight: 36,
		paddingHorizontal: 14,
	},
	chipLabel: {
		fontSize: 15,
		lineHeight: 20,
	},
	chips: {
		flexDirection: "row",
		flexWrap: "wrap",
		gap: 8,
		marginHorizontal: 16,
		marginTop: 12,
	},
	create: {
		marginTop: 12,
	},
	loading: {
		paddingVertical: 32,
	},
})
