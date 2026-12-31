import { getErrorMessage, useBookmarksStore, useVaultStore } from "@pitaya/core"
import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useRef, useState } from "react"
import { ActivityIndicator, FlatList, Platform, StyleSheet } from "react-native"
import type { SearchBarCommands } from "react-native-screens"

import { EmptyState } from "@/components/ui/EmptyState"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { SearchBar } from "@/components/ui/SearchBar"
import { toast } from "@/features/feedback/useToast"
import { dismissSheet } from "@/features/navigation/routes"
import { NoteMatchRow } from "@/features/search/NoteMatchRow"
import { type NoteMatch, useNoteTitleMatches } from "@/features/search/useNoteTitleMatches"
import { useEnsureVaultIndexed } from "@/features/search/vaultIndexing"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"
const FIELD_DELAY_MS = 350
const RESULT_LIMIT = 20

/** Points a bookmark whose note is gone to another note. */
export function FindNoteSheet() {
	const { colors } = useMobileColors()
	const { bookmark, query: initialQuery = "" } = useLocalSearchParams<{
		bookmark: string
		query?: string
	}>()
	const vault = useVaultStore((state) => state.vault)
	const searchBarRef = useRef<SearchBarCommands>(null)
	const [query, setQuery] = useState(initialQuery)
	const { notes, pending } = useNoteTitleMatches(query, RESULT_LIMIT)
	useEnsureVaultIndexed()

	useEffect(() => {
		const timer = setTimeout(() => {
			if (initialQuery) searchBarRef.current?.setText(initialQuery)
			if (IS_IOS) searchBarRef.current?.focus()
		}, FIELD_DELAY_MS)
		return () => clearTimeout(timer)
	}, [initialQuery])

	const choose = (note: NoteMatch) => {
		dismissSheet()
		if (!vault) return
		void useBookmarksStore
			.getState()
			.renameBookmarkPath(vault.path, bookmark, note.filePath)
			.then(() => toast("Bookmark updated"))
			.catch((error: unknown) => toast(getErrorMessage(error)))
	}

	return (
		<>
			<Stack.Screen
				options={{
					headerLeft: IS_IOS
						? undefined
						: () => (
								<HeaderIconButton
									accessibilityLabel="Close"
									icon={{ name: "close", sf: "xmark" }}
									onPress={dismissSheet}
								/>
							),
					title: "Find note",
				}}
			/>
			<SearchBar
				autoCapitalize="none"
				autoFocus
				hideNavigationBar={false}
				hideWhenScrolling={false}
				obscureBackground={false}
				onChangeText={(event) => setQuery(event.nativeEvent.text)}
				placeholder="Note title"
				placement="stacked"
				ref={searchBarRef}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="left">
					<Stack.Toolbar.Button accessibilityLabel="Close" icon="xmark" onPress={dismissSheet} />
				</Stack.Toolbar>
			) : null}
			<FlatList
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				data={notes}
				keyboardDismissMode="on-drag"
				keyboardShouldPersistTaps="handled"
				keyExtractor={(note) => note.id}
				ListEmptyComponent={
					pending ? (
						<ActivityIndicator color={colors.tint} style={styles.loading} />
					) : (
						<EmptyState
							icon={{ name: "search", sf: "magnifyingglass" }}
							title={query.trim() ? "No matching notes" : "No recent notes"}
						/>
					)
				}
				renderItem={({ index, item }) => (
					<NoteMatchRow
						first={index === 0}
						last={index === notes.length - 1}
						note={item}
						onPress={() => choose(item)}
						query={query}
						vaultName={vault?.name ?? "Vault"}
					/>
				)}
				style={{ backgroundColor: IS_IOS ? colors.groupedBackground : colors.background }}
			/>
		</>
	)
}

const styles = StyleSheet.create({
	content: {
		paddingBottom: 32,
		paddingTop: 12,
	},
	loading: {
		paddingVertical: 24,
	},
})
