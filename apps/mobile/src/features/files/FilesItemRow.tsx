import { executeCommand } from "@pitaya/commands"
import { FILE_COMMAND_IDS, useBookmarksStore, useVaultStore } from "@pitaya/core"
import type { Href } from "expo-router"
import { Platform, StyleSheet, View } from "react-native"

import { toast } from "@/features/feedback/useToast"
import { useEntryMenuGroups } from "@/features/file-explorer/useEntryMenuGroups"
import { FolderRow, NoteRow } from "@/features/files/FileRow"
import type { FilesItem } from "@/features/files/useFilesScreenModel"
import { openDatabase, openFolder, openNote, openPdf } from "@/features/navigation/routes"
import { excerptBelowTitle, useNoteExcerpt } from "@/features/search/noteExcerpts"
import { useMobileColors } from "@/hooks/useMobileColors"
import { triggerDeleteHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"

function NoteItem({ item }: { item: Extract<FilesItem, { kind: "note" }> }) {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const bookmarked = useBookmarksStore((state) =>
		vaultPath ? state.isBookmarked(vaultPath, item.entry.path) : false,
	)
	const readsNote = !item.pdf && item.excerpt === undefined
	const read = useNoteExcerpt(readsNote ? item.entry.path : null, item.entry.mtime)
	const excerpt = item.excerpt ?? (read ? excerptBelowTitle(read, item.title) : undefined)
	const toggleBookmark = useBookmarksStore((state) => state.toggleBookmark)
	const menuGroups = useEntryMenuGroups()

	return (
		<NoteRow
			bookmarked={bookmarked}
			detail={item.detail}
			excerpt={excerpt}
			href={
				{ params: { filePath: item.entry.path }, pathname: item.pdf ? "/pdf" : "/note" } as Href
			}
			icon={item.pdf ? { name: "book", sf: "doc.richtext" } : undefined}
			menuGroups={menuGroups(item.entry)}
			onBookmark={() => {
				if (!vaultPath) return
				void toggleBookmark(vaultPath, item.entry.path).then((result) =>
					toast(result.bookmarked ? "Bookmarked" : "Removed bookmark"),
				)
			}}
			onDelete={() => {
				triggerDeleteHaptic()
				executeCommand(FILE_COMMAND_IDS.delete, {
					payload: { filePath: item.entry.path },
					source: "menu",
				})
			}}
			onPress={() =>
				item.pdf ? openPdf(item.entry.path) : openNote(item.entry.path, { reuseActive: true })
			}
			title={item.title}
		/>
	)
}

function FolderItem({ item }: { item: Extract<FilesItem, { kind: "folder" }> }) {
	const menuGroups = useEntryMenuGroups()
	return (
		<FolderRow
			href={
				(item.database
					? { params: { folderPath: item.entry.path }, pathname: "/database" }
					: { params: { path: item.entry.path }, pathname: "/folder" }) as Href
			}
			icon={item.database ? { name: "table", sf: "tablecells" } : undefined}
			menuGroups={menuGroups(item.entry)}
			onPress={() => (item.database ? openDatabase(item.entry.path) : openFolder(item.entry.path))}
			title={item.title}
			value={item.noteCount > 0 ? String(item.noteCount) : undefined}
		/>
	)
}

export function FilesItemRow({
	first,
	item,
	last,
}: {
	first: boolean
	item: FilesItem
	last: boolean
}) {
	const { colors } = useMobileColors()
	return (
		<View
			style={[
				styles.card,
				first ? styles.cardFirst : null,
				last ? styles.cardLast : null,
				!IS_IOS && !last ? styles.cardGap : null,
			]}
		>
			{item.kind === "folder" ? <FolderItem item={item} /> : <NoteItem item={item} />}
			{IS_IOS && !last ? (
				<View style={[styles.separatorTrack, { backgroundColor: colors.cell }]}>
					<View style={[styles.separator, { backgroundColor: colors.separator }]} />
				</View>
			) : null}
		</View>
	)
}

const styles = StyleSheet.create({
	card: {
		borderCurve: "continuous",
		marginHorizontal: 16,
		overflow: "hidden",
	},
	cardFirst: {
		borderTopLeftRadius: IS_IOS ? 26 : 20,
		borderTopRightRadius: IS_IOS ? 26 : 20,
	},
	cardGap: {
		marginBottom: 2,
	},
	cardLast: {
		borderBottomLeftRadius: IS_IOS ? 26 : 20,
		borderBottomRightRadius: IS_IOS ? 26 : 20,
	},
	separator: {
		height: StyleSheet.hairlineWidth,
		marginHorizontal: 16,
	},
	separatorTrack: {
		height: StyleSheet.hairlineWidth,
	},
})
