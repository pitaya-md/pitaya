import { Platform, Pressable, StyleSheet, Text, View } from "react-native"

import { DueLabel, OptionPill, PersonLabel } from "@/features/database/DatabaseCells"
import { DatabaseRowMenu } from "@/features/database/DatabaseRowMenu"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"

export function DatabaseGalleryView({ database }: { database: OpenDatabase }) {
	const { colors } = useMobileColors()

	return (
		<View style={styles.grid}>
			{database.page.rows.map((row) => (
					<DatabaseRowMenu key={row.path} database={database} row={row}>
						{(handlers) => (
							<Pressable
								accessibilityRole="button"
								android_ripple={{ color: colors.hover }}
								onLongPress={handlers.onLongPress}
								onPress={handlers.onPress}
								style={[
									styles.card,
									{ backgroundColor: colors.cell, borderColor: colors.borderSubtle },
								]}
							>
								<View style={[styles.cover, { backgroundColor: colors.secondaryBackground }]}>
									<Text
										numberOfLines={5}
										style={[styles.coverText, { color: colors.secondaryLabel }]}
									>
										{row.excerpt}
									</Text>
								</View>
								<View style={styles.body}>
									<Text numberOfLines={2} style={[styles.title, { color: colors.label }]}>
										{row.title}
									</Text>
									<View style={styles.meta}>
										{row.status ? <OptionPill option={row.status} /> : null}
										{row.owner ? <PersonLabel name={row.owner} showName={false} size={18} /> : null}
										{row.due ? <DueLabel due={row.due} small /> : null}
									</View>
								</View>
							</Pressable>
						)}
					</DatabaseRowMenu>
			))}
		</View>
	)
}

const styles = StyleSheet.create({
	body: {
		gap: 8,
		padding: 12,
	},
	card: {
		borderCurve: "continuous",
		borderRadius: 20,
		borderWidth: StyleSheet.hairlineWidth,
		overflow: "hidden",
		width: "48%",
	},
	cover: {
		height: 112,
		padding: 12,
	},
	coverText: {
		fontSize: 12,
		lineHeight: 16,
	},
	grid: {
		flexDirection: "row",
		flexWrap: "wrap",
		gap: 12,
		justifyContent: "space-between",
		paddingHorizontal: 16,
		paddingVertical: 8,
	},
	meta: {
		alignItems: "center",
		flexDirection: "row",
		flexWrap: "wrap",
		gap: 6,
	},
	title: {
		fontSize: IS_IOS ? 16 : 15,
		fontWeight: "600",
		lineHeight: 21,
	},
})
