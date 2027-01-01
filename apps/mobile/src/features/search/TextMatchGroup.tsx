import { Platform, Pressable, StyleSheet, Text, View } from "react-native"

import { GroupedList } from "@/components/ui/GroupedList"
import { PassageText } from "@/features/search/SearchSnippetText"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { FoundNote } from "@/platform/search"

const IS_IOS = Platform.OS === "ios"

/** A note with the lines of its text that match. */
export function TextMatchGroup({
	note,
	onOpen,
	vaultName,
}: {
	note: FoundNote
	onOpen: () => void
	vaultName: string
}) {
	const { colors } = useMobileColors()
	const { folder, matches, passages, title } = note
	const pressedStyle = ({ pressed }: { pressed: boolean }) => ({
		backgroundColor: pressed && IS_IOS ? colors.hover : "transparent",
	})
	return (
		<View style={styles.group}>
			<GroupedList>
				<Pressable
					accessibilityRole="button"
					android_ripple={{ color: colors.hover }}
					onPress={onOpen}
					style={(state) => [styles.header, pressedStyle(state)]}
				>
					<View style={styles.titles}>
						<Text numberOfLines={1} style={[styles.title, { color: colors.label }]}>
							{title}
						</Text>
						<Text numberOfLines={1} style={[styles.path, { color: colors.secondaryLabel }]}>
							{folder ? folder.slice(folder.lastIndexOf("/") + 1) : vaultName}
						</Text>
					</View>
					{matches > 0 ? (
						<Text style={[styles.count, { color: colors.secondaryLabel }]}>{String(matches)}</Text>
					) : null}
				</Pressable>
				{passages.map((passage, index) => (
					<Pressable
						accessibilityRole="button"
						android_ripple={{ color: colors.hover }}
						key={index}
						onPress={onOpen}
						style={(state) => [styles.hit, pressedStyle(state)]}
					>
						<PassageText passage={passage} />
					</Pressable>
				))}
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
