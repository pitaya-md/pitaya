import type { FolderNoteCount } from "@pitaya/core"
import type { VaultTag } from "@pitaya/platform"
import { Platform, ScrollView } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { GroupedList, GroupedRow, GroupedSectionHeader } from "@/components/ui/GroupedList"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useTabBarSpace } from "@/features/navigation/tabBarSpace"
import type { SearchFilter, SearchMode } from "@/features/search/searchQuery"
import { useMobileColors } from "@/hooks/useMobileColors"

const ICON_SIZE = Platform.OS === "ios" ? 18 : 22

function countNotes(count: number): string {
	return `${count} ${count === 1 ? "note" : "notes"}`
}

/** The folders or tags that complete `path:` or `tag:` in the field. */
export function FilterValues({
	folders,
	mode,
	onChoose,
	tags,
}: {
	folders: readonly FolderNoteCount[]
	mode: Extract<SearchMode, { kind: "values" }>
	onChoose: (filter: SearchFilter) => void
	tags: readonly VaultTag[]
}) {
	const { colors } = useMobileColors()
	const tabBarSpace = useTabBarSpace()
	const isFolder = mode.key === "path"
	const values = isFolder
		? folders.map(({ noteCount, path }) => ({ count: noteCount, label: path, value: path }))
		: tags.map(({ notes: count, tag }) => ({ count, label: `#${tag}`, value: tag }))
	const prefix = mode.prefix.toLowerCase()
	const matching = values.filter(({ value }) => value.toLowerCase().startsWith(prefix))
	return (
		<ScrollView
			contentContainerStyle={{ paddingBottom: tabBarSpace + 32 }}
			contentInsetAdjustmentBehavior="automatic"
			keyboardDismissMode="on-drag"
			keyboardShouldPersistTaps="handled"
			style={{ backgroundColor: colors.groupedBackground }}
		>
			<GroupedSectionHeader>{isFolder ? "Folders" : "Tags"}</GroupedSectionHeader>
			{matching.length > 0 ? (
				<GroupedList>
					{matching.map(({ count, label, value }) => (
						<GroupedRow
							key={value}
							leading={
								<SymbolIcon
									color={colors.secondaryLabel}
									name={isFolder ? "folder" : "hash"}
									size={ICON_SIZE}
								/>
							}
							onPress={() => onChoose({ key: mode.key, value })}
							title={label}
							value={countNotes(count)}
						/>
					))}
				</GroupedList>
			) : (
				<EmptyState title={isFolder ? "No folders match" : "No tags match"} />
			)}
		</ScrollView>
	)
}
