import { Stack } from "expo-router"
import { useEffect, useRef } from "react"
import type { SearchBarCommands } from "react-native-screens"

import { SearchBar } from "@/components/ui/SearchBar"
import { SEARCH_PLACEHOLDER, type SearchHeaderProps } from "@/features/search/searchHeaderTypes"

const FOCUS_DELAY_MS = 350

export function SearchHeader({
	filters,
	folders,
	onChangeText,
	onClear,
	onClearFilters,
	onSelectFolder,
	onSubmit,
	onToggleTag,
	request,
	tags,
}: SearchHeaderProps) {
	const searchBarRef = useRef<SearchBarCommands>(null)
	const folder = filters.find((filter) => filter.key === "path")?.value ?? null
	const selectedTags = filters.flatMap((filter) => (filter.key === "tag" ? [filter.value] : []))
	const filtered = filters.length > 0

	useEffect(() => {
		if (!request) return
		searchBarRef.current?.setText(request.text)
		if (!request.focus) return
		const timer = setTimeout(() => searchBarRef.current?.focus(), FOCUS_DELAY_MS)
		return () => clearTimeout(timer)
	}, [request])

	return (
		<>
			<Stack.Screen options={{ title: "Search" }} />
			<SearchBar
				autoCapitalize="none"
				hideWhenScrolling={false}
				onCancelButtonPress={onClear}
				onChangeText={(event) => onChangeText(event.nativeEvent.text)}
				onSearchButtonPress={onSubmit}
				placeholder={SEARCH_PLACEHOLDER}
				ref={searchBarRef}
			/>
			<Stack.Toolbar placement="right">
				<Stack.Toolbar.Menu
					accessibilityLabel="Filters"
					icon={
						filtered
							? "line.3.horizontal.decrease.circle.fill"
							: "line.3.horizontal.decrease.circle"
					}
					title="Search in"
				>
					<Stack.Toolbar.Menu icon="folder" title={folder ? `Folder: ${folder}` : "Folder"}>
						<Stack.Toolbar.MenuAction isOn={!folder} onPress={() => onSelectFolder(null)}>
							Any folder
						</Stack.Toolbar.MenuAction>
						{folders.map((entry) => (
							<Stack.Toolbar.MenuAction
								isOn={folder === entry.path}
								key={entry.path}
								onPress={() => onSelectFolder(entry.path)}
							>
								{entry.path}
							</Stack.Toolbar.MenuAction>
						))}
					</Stack.Toolbar.Menu>
					<Stack.Toolbar.Menu
						icon="number"
						title={selectedTags.length > 0 ? `Tags: ${selectedTags.length}` : "Tags"}
					>
						{tags.map((entry) => (
							<Stack.Toolbar.MenuAction
								isOn={selectedTags.includes(entry.tag)}
								key={entry.tag}
								onPress={() => onToggleTag(entry.tag)}
								unstable_keepPresented
							>
								{`#${entry.tag}`}
							</Stack.Toolbar.MenuAction>
						))}
					</Stack.Toolbar.Menu>
					<Stack.Toolbar.MenuAction
						destructive
						hidden={!filtered}
						icon="xmark.circle"
						onPress={onClearFilters}
					>
						Clear filters
					</Stack.Toolbar.MenuAction>
				</Stack.Toolbar.Menu>
			</Stack.Toolbar>
		</>
	)
}
