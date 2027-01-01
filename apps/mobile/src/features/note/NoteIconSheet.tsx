import { Stack } from "expo-router"
import { useDeferredValue, useMemo, useState } from "react"
import {
	Platform,
	Pressable,
	SectionList,
	StyleSheet,
	Text,
	useWindowDimensions,
	View,
} from "react-native"

import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { SearchBar } from "@/components/ui/SearchBar"
import { dismissSheet } from "@/features/navigation/routes"
import { useSheetFilePath } from "@/features/note/noteSheetParams"
import { setNoteIcon } from "@/features/note/setNoteIcon"
import { useKeyboardHeight } from "@/hooks/useKeyboardHeight"
import { useMobileColors } from "@/hooks/useMobileColors"
import { type EmojiGroup, findEmoji } from "@/platform/emoji"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"
const CELL = 48
const INSET = 12
const REMOVE_LABEL = "Remove icon"

type Emoji = EmojiGroup["emoji"][number]

function inRows({ emoji, title }: EmojiGroup, columns: number): { data: Emoji[][]; title: string } {
	const data: Emoji[][] = []
	for (let start = 0; start < emoji.length; start += columns) {
		data.push(emoji.slice(start, start + columns))
	}
	return { data, title }
}

/** Picks the emoji that stands above the title of a note. */
export function NoteIconSheet() {
	const filePath = useSheetFilePath()
	const { colors } = useMobileColors()
	const { width } = useWindowDimensions()
	const keyboardHeight = useKeyboardHeight()
	const [query, setQuery] = useState("")
	const wanted = useDeferredValue(query)
	const columns = Math.max(Math.floor((width - 2 * INSET) / CELL), 1)
	const sections = useMemo(
		() => findEmoji(wanted).map((group) => inRows(group, columns)),
		[columns, wanted],
	)

	function choose(icon: string | null): void {
		triggerSelectionHaptic()
		if (filePath) void setNoteIcon(filePath, icon)
		dismissSheet()
	}

	return (
		<>
			<Stack.Screen
				options={{
					headerRight: IS_IOS
						? undefined
						: () => (
								<HeaderIconButton
									accessibilityLabel={REMOVE_LABEL}
									icon={{ name: "trash", sf: "trash" }}
									onPress={() => choose(null)}
								/>
							),
					title: "Icon",
				}}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Button
						accessibilityLabel={REMOVE_LABEL}
						icon="trash"
						onPress={() => choose(null)}
					/>
				</Stack.Toolbar>
			) : null}
			<SearchBar
				autoCapitalize="none"
				hideWhenScrolling={false}
				onChangeText={(event) => setQuery(event.nativeEvent.text)}
				placeholder="Search emoji"
			/>
			<SectionList
				contentContainerStyle={{ paddingBottom: keyboardHeight + 32, paddingHorizontal: INSET }}
				contentInsetAdjustmentBehavior="automatic"
				initialNumToRender={12}
				keyboardShouldPersistTaps="handled"
				keyExtractor={(row) => row[0].text}
				ListEmptyComponent={
					<Text style={[styles.title, { color: colors.secondaryLabel }]}>No emoji found</Text>
				}
				nestedScrollEnabled
				renderItem={({ item }) => (
					<View style={styles.row}>
						{item.map(({ name, text }) => (
							<Pressable
								accessibilityLabel={name}
								accessibilityRole="button"
								key={text}
								onPress={() => choose(text)}
								style={({ pressed }) => [
									styles.cell,
									{
										backgroundColor: pressed ? colors.hover : undefined,
										width: (width - 2 * INSET) / columns,
									},
								]}
							>
								<Text allowFontScaling={false} style={styles.emoji}>
									{text}
								</Text>
							</Pressable>
						))}
					</View>
				)}
				renderSectionHeader={({ section }) =>
					section.title ? (
						<Text style={[styles.title, { color: colors.secondaryLabel }]}>{section.title}</Text>
					) : null
				}
				sections={sections}
				stickySectionHeadersEnabled={false}
				style={{ backgroundColor: colors.background }}
			/>
		</>
	)
}

const styles = StyleSheet.create({
	cell: {
		alignItems: "center",
		borderRadius: 12,
		height: CELL,
		justifyContent: "center",
	},
	emoji: {
		fontSize: 28,
		lineHeight: 36,
	},
	row: {
		flexDirection: "row",
	},
	title: {
		fontSize: 13,
		fontWeight: "600",
		paddingBottom: 4,
		paddingHorizontal: 8,
		paddingTop: 16,
	},
})
