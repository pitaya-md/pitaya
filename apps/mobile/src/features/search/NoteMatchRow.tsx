import { Text, View } from "react-native"

import { ListCell, listCellStyles } from "@/features/search/ListCell"
import { HighlightedTitle } from "@/features/search/SearchSnippetText"
import type { NoteMatch } from "@/features/search/useNoteTitleMatches"
import { useMobileColors } from "@/hooks/useMobileColors"
import { formatRelativeTime } from "@/utils/time"

export function NoteMatchRow({
	first,
	last,
	note,
	onPress,
	query,
	vaultName,
}: {
	first: boolean
	last: boolean
	note: NoteMatch
	onPress: () => void
	query: string
	vaultName: string
}) {
	const { colors } = useMobileColors()
	return (
		<ListCell first={first} last={last} onPress={onPress}>
			<View style={listCellStyles.body}>
				<HighlightedTitle query={query} title={note.title} />
				<Text
					numberOfLines={1}
					style={[listCellStyles.subtitle, { color: colors.secondaryLabel }]}
				>
					{note.folder ? note.folder.slice(note.folder.lastIndexOf("/") + 1) : vaultName}
				</Text>
			</View>
			{note.modifiedAt ? (
				<Text style={[listCellStyles.value, { color: colors.secondaryLabel }]}>
					{formatRelativeTime(note.modifiedAt, "short")}
				</Text>
			) : null}
		</ListCell>
	)
}
