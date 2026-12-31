import { Stack, useFocusEffect } from "expo-router"
import { type ComponentRef, useCallback, useEffect, useRef } from "react"
import { Pressable, StyleSheet, TextInput, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { SymbolIcon } from "@/components/ui/Symbol"
import { SEARCH_PLACEHOLDER, type SearchHeaderProps } from "@/features/search/searchHeaderTypes"
import { useMobileColors } from "@/hooks/useMobileColors"
import { GLASS } from "@/theme/glass"

const FOCUS_DELAY_MS = 100

function buildFilterGroups({
	filters,
	folders,
	onClearFilters,
	onSelectFolder,
	onToggleTag,
	tags,
}: SearchHeaderProps): MenuGroup[] {
	const isOn = (key: string, value: string) =>
		filters.some((filter) => filter.key === key && filter.value === value)
	const groups: MenuGroup[] = [
		[
			{
				checked: !filters.some((filter) => filter.key === "path"),
				key: "folder:any",
				label: "Any folder",
				onPress: () => onSelectFolder(null),
			},
			...folders.map((folder) => ({
				checked: isOn("path", folder.path),
				key: `folder:${folder.path}`,
				label: folder.path,
				onPress: () => onSelectFolder(folder.path),
			})),
		],
		tags.map((entry) => ({
			checked: isOn("tag", entry.tag),
			key: `tag:${entry.tag}`,
			label: `#${entry.tag}`,
			onPress: () => onToggleTag(entry.tag),
		})),
	]
	if (filters.length > 0) {
		groups.push([
			{ destructive: true, key: "clear", label: "Clear filters", onPress: onClearFilters },
		])
	}
	return groups
}

export function SearchHeader(props: SearchHeaderProps) {
	const { onChangeText, onClear, onSubmit, request, text } = props
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const inputRef = useRef<ComponentRef<typeof TextInput>>(null)
	const emptyRef = useRef(true)

	useEffect(() => {
		emptyRef.current = text === ""
	}, [text])

	useFocusEffect(
		useCallback(() => {
			if (!emptyRef.current) return
			const timer = setTimeout(() => inputRef.current?.focus(), FOCUS_DELAY_MS)
			return () => clearTimeout(timer)
		}, []),
	)

	useEffect(() => {
		if (!request?.focus) return
		const timer = setTimeout(() => inputRef.current?.focus(), FOCUS_DELAY_MS)
		return () => clearTimeout(timer)
	}, [request])

	return (
		<>
			<Stack.Screen options={{ headerShown: false }} />
			<View
				style={[
					styles.bar,
					{ backgroundColor: colors.groupedBackground, paddingTop: insets.top + 8 },
				]}
			>
				<View style={[styles.field, GLASS[colors.scheme].header]}>
					<SymbolIcon color={colors.secondaryLabel} name="search" size={20} />
					<TextInput
						accessibilityLabel="Search"
						autoCapitalize="none"
						autoCorrect={false}
						cursorColor={colors.tint}
						onChangeText={onChangeText}
						onSubmitEditing={onSubmit}
						placeholder={SEARCH_PLACEHOLDER}
						placeholderTextColor={colors.secondaryLabel}
						ref={inputRef}
						returnKeyType="search"
						style={[styles.input, { color: colors.label }]}
						value={text}
					/>
					{text || props.filters.length > 0 ? (
						<Pressable
							accessibilityLabel="Clear search"
							accessibilityRole="button"
							onPress={onClear}
							style={styles.clear}
						>
							<SymbolIcon color={colors.secondaryLabel} name="close" size={18} />
						</Pressable>
					) : null}
				</View>
				<NativeMenu
					accessibilityLabel="Filters"
					groups={buildFilterGroups(props)}
					header="Search in"
					icon={{ name: "list-filter", sf: "line.3.horizontal.decrease.circle" }}
				/>
			</View>
		</>
	)
}

const styles = StyleSheet.create({
	bar: {
		alignItems: "center",
		flexDirection: "row",
		gap: 6,
		paddingBottom: 8,
		paddingHorizontal: 16,
	},
	clear: {
		alignItems: "center",
		height: 48,
		justifyContent: "center",
		width: 44,
	},
	field: {
		alignItems: "center",
		borderRadius: 24,
		flex: 1,
		flexDirection: "row",
		gap: 10,
		height: 48,
		paddingLeft: 16,
	},
	input: {
		flex: 1,
		fontSize: 17,
		height: 48,
		padding: 0,
	},
})
