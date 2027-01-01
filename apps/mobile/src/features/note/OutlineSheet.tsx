import type { NoteHeading } from "@pitaya/core"
import { Stack } from "expo-router"
import { Platform } from "react-native"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { dismissSheet, openNote } from "@/features/navigation/routes"
import { useSheetFilePath } from "@/features/note/noteSheetParams"
import {
	revealHeading,
	useNoteBacklinks,
	useNoteHeadings,
	useUnlinkedMentions,
} from "@/features/note/useNoteOutline"

const IS_IOS = Platform.OS === "ios"
const INDENT = " "

function plainContext(context: string): string {
	return context.replace(/\[\[([^\]|]+)(\|([^\]]+))?\]\]/g, (_match, target, _alias, alias) =>
		String(alias ?? target),
	)
}

function headingRows(headings: NoteHeading[]) {
	const minLevel = Math.min(...headings.map((heading) => heading.level))
	return headings.map((heading) => (
		<FormRow
			key={`${heading.line}-${heading.text}`}
			onPress={() => {
				revealHeading(heading)
				dismissSheet()
			}}
			title={`${INDENT.repeat(heading.level - minLevel)}${heading.text}`}
		/>
	))
}

export function OutlineSheet() {
	const filePath = useSheetFilePath()
	const headings = useNoteHeadings(filePath)
	const foundBacklinks = useNoteBacklinks(filePath)
	const unlinked = useUnlinkedMentions(filePath, foundBacklinks)
	const backlinks = foundBacklinks ?? []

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
			<NativeForm>
				<FormSection
					footer={headings.length === 0 ? "Headings in this note show up here." : undefined}
					title="Headings"
				>
					{headings.length > 0 ? headingRows(headings) : null}
				</FormSection>
				<FormSection
					footer={backlinks.length === 0 ? "Notes that link here show up here." : undefined}
					title={`Backlinks · ${backlinks.length}`}
				>
					{backlinks.map((backlink) => (
						<FormRow
							chevron
							icon={{ name: "file-text", sf: "doc.text" }}
							key={backlink.path}
							onPress={() => {
								dismissSheet()
								openNote(backlink.path)
							}}
							subtitle={plainContext(backlink.passage) || undefined}
							title={backlink.title}
						/>
					))}
				</FormSection>
				{unlinked.length > 0 ? (
					<FormSection title="Unlinked mentions">
						{unlinked.map((mention) => (
							<FormRow
								icon={{ name: "file-text", sf: "doc.text" }}
								key={mention.sourcePath}
								onPress={() => {
									dismissSheet()
									openNote(mention.sourcePath)
								}}
								subtitle={mention.context}
								title={mention.title}
							/>
						))}
					</FormSection>
				) : null}
			</NativeForm>
		</>
	)
}
