import { getParentPath } from "@pitaya/core"
import type { SearchResult } from "@pitaya/search"
import { Platform, Pressable, StyleSheet, Text, View } from "react-native"

import { GroupedList } from "@/components/ui/GroupedList"
import { SearchSnippetText } from "@/features/search/SearchSnippetText"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"

/** A note with the lines of its text that match. */
export function TextMatchGroup({
	onOpen,
	result,
	vaultName,
}: {
	onOpen: (matchIndex: number) => void
	result: SearchResult
	vaultName: string
}) {
	const { colors } = useMobileColors()
	const folder = getParentPath(result.id)
	const matches = result.matchCount || result.snippets.length
	const pressedStyle = ({ pressed }: { pressed: boolean }) => ({
		backgroundColor: pressed && IS_IOS ? colors.hover : "transparent",
	})
	return (
		<View style={styles.group}>
			<GroupedList>
				<Pressable
					accessibilityRole="button"
					android_ripple={{ color: colors.hover }}
					onPress={() => onOpen(0)}
					style={(state) => [styles.header, pressedStyle(state)]}
				>
					<View style={styles.titles}>
						<Text numberOfLines={1} style={[styles.title, { color: colors.label }]}>
							{result.title}
						</Text>
						<Text numberOfLines={1} style={[styles.path, { color: colors.secondaryLabel }]}>
							{folder ? folder.slice(folder.lastIndexOf("/") + 1) : vaultName}
						</Text>
					</View>
					{matches > 0 ? (
						<Text style={[styles.count, { color: colors.secondaryLabel }]}>{String(matches)}</Text>
					) : null}
				</Pressable>
				{result.snippets.map((snippet, index) => {
					const matchIndex = result.snippets
						.slice(0, index)
						.reduce((total, candidate) => total + candidate.ranges.length, 0)
					return (
						<Pressable
							accessibilityRole="button"
							android_ripple={{ color: colors.hover }}
							key={`${index}:${snippet.text}`}
							onPress={() => onOpen(matchIndex)}
							style={(state) => [styles.hit, pressedStyle(state)]}
						>
							<SearchSnippetText snippet={snippet} />
						</Pressable>
					)
				})}
			</GroupedList>
		</View>
	)
}

const styles = StyleSheet.create({
	count: {
		fontSize: IS_IOS ? 15 : 14,
		fontVariant: ["tabular-nums"],
		lineHeight: 20,
	},
	group: {
		marginBottom: 10,
	},
	header: {
		alignItems: "center",
		flexDirection: "row",
		gap: 12,
		minHeight: IS_IOS ? 56 : 64,
		paddingHorizontal: 16,
		paddingVertical: 8,
	},
	hit: {
		minHeight: 44,
		paddingHorizontal: 16,
		paddingVertical: 10,
	},
	path: {
		fontSize: IS_IOS ? 13 : 14,
		lineHeight: IS_IOS ? 18 : 20,
	},
	title: {
		fontSize: IS_IOS ? 17 : 16,
		fontWeight: IS_IOS ? "600" : "500",
		lineHeight: IS_IOS ? 22 : 24,
	},
	titles: {
		flex: 1,
		minWidth: 0,
	},
})
