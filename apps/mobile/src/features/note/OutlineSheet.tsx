import { Stack } from "expo-router"
import { Platform, SectionList, StyleSheet } from "react-native"

import { GroupedFooter, GroupedSectionHeader } from "@/components/ui/GroupedList"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { InsetListRow } from "@/components/ui/InsetListRow"
import { SymbolIcon } from "@/components/ui/Symbol"
import { dismissSheet, openNote } from "@/features/navigation/routes"
import { useSheetFilePath } from "@/features/note/noteSheetParams"
import {
	revealHeading,
	useNoteBacklinks,
	useNoteHeadings,
	useUnlinkedMentions,
} from "@/features/note/useNoteOutline"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { NoteHeading } from "@/notes/outline"

const IS_IOS = Platform.OS === "ios"
const INDENT = " "

function plainContext(context: string): string {
	return context.replace(/\[\[([^\]|]+)(\|([^\]]+))?\]\]/g, (_match, target, _alias, alias) =>
		String(alias ?? target),
	)
}

interface OutlineRow {
	isNote: boolean
	key: string
	onPress: () => void
	subtitle?: string
	title: string
}

interface OutlineSection {
	data: OutlineRow[]
	emptyText?: string
	title: string
}

function headingRows(headings: NoteHeading[]): OutlineRow[] {
	const minLevel = headings.reduce((level, heading) => Math.min(level, heading.level), 6)
	return headings.map((heading) => ({
		isNote: false,
		key: `${heading.line}`,
		onPress: () => {
			revealHeading(heading)
			dismissSheet()
		},
		title: `${INDENT.repeat(heading.level - minLevel)}${heading.text}`,
	}))
}

function noteRow(path: string, title: string, context: string): OutlineRow {
	return {
		isNote: true,
		key: path,
		onPress: () => {
			dismissSheet()
			openNote(path)
		},
		subtitle: context || undefined,
		title,
	}
}

export function OutlineSheet() {
	const filePath = useSheetFilePath()
	const headings = useNoteHeadings(filePath)
	const foundBacklinks = useNoteBacklinks(filePath)
	const unlinked = useUnlinkedMentions(filePath, foundBacklinks)
	const { colors } = useMobileColors()
	const backlinks = foundBacklinks ?? []
	const sections: OutlineSection[] = [
		{
			data: headingRows(headings),
			emptyText: "Headings in this note show up here.",
			title: "Headings",
		},
		{
			data: backlinks.map(({ passage, path, title }) =>
				noteRow(path, title, plainContext(passage)),
			),
			emptyText: "Notes that link here show up here.",
			title: `Backlinks · ${backlinks.length}`,
		},
	]
	if (unlinked.length > 0) {
		sections.push({
			data: unlinked.map(({ context, sourcePath, title }) => noteRow(sourcePath, title, context)),
			title: "Unlinked mentions",
		})
	}

	return (
		<>
			<Stack.Screen
				options={{
					title: "Outline",
					headerRight: IS_IOS
						? undefined
						: () => (
								<HeaderIconButton
									accessibilityLabel="Close"
									icon={{ name: "close", sf: "xmark" }}
									onPress={dismissSheet}
								/>
							),
				}}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Button onPress={dismissSheet} variant="done">
						Done
					</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
			<SectionList
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				keyExtractor={(row) => row.key}
				nestedScrollEnabled
				renderItem={({ index, item, section }) => (
					<InsetListRow
						chevron={item.isNote}
						first={index === 0}
						last={index === section.data.length - 1}
						leading={
							item.isNote ? (
								<SymbolIcon color={colors.secondaryLabel} name="file-text" />
							) : undefined
						}
						onPress={item.onPress}
						subtitle={item.subtitle}
						title={item.title}
					/>
				)}
				renderSectionFooter={({ section }) =>
					section.data.length === 0 && section.emptyText ? (
						<GroupedFooter>{section.emptyText}</GroupedFooter>
					) : null
				}
				renderSectionHeader={({ section }) => (
					<GroupedSectionHeader>{section.title}</GroupedSectionHeader>
				)}
				sections={sections}
				stickySectionHeadersEnabled={false}
				style={{ backgroundColor: colors.groupedBackground }}
			/>
		</>
	)
}

const styles = StyleSheet.create({
	content: {
		paddingBottom: 32,
	},
})
