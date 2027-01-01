import { Platform, Pressable, ScrollView, StyleSheet, Text, View } from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { DueLabel, PersonLabel } from "@/features/database/DatabaseCells"
import { DatabaseRowMenu } from "@/features/database/DatabaseRowMenu"
import { type DatabaseCollectionProps, GroupLabel } from "@/features/database/DatabaseTableView"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"
const COLUMN_WIDTH = 280

export function DatabaseBoardView({
	database,
	onCreate,
}: Pick<DatabaseCollectionProps, "database" | "onCreate">) {
	const { colors } = useMobileColors()
	const { group: groupKey, groups, rows } = database.page

	return (
		<ScrollView
			accessibilityLabel="Board"
			contentContainerStyle={styles.board}
			horizontal
			showsHorizontalScrollIndicator={false}
		>
			{groups.map((group) => (
				<View
					accessibilityLabel={group.label || "All notes"}
					key={group.id}
					style={[styles.column, { backgroundColor: colors.secondaryBackground }]}
				>
					<View style={styles.columnHeader}>
						<GroupLabel group={group} />
						<Text style={[styles.count, { color: colors.secondaryLabel }]}>
							{group.rows.length}
						</Text>
					</View>
					{group.rows.map((place) => {
						const row = rows[place]
						return (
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
										<Text numberOfLines={3} style={[styles.cardTitle, { color: colors.label }]}>
											{row.title}
										</Text>
										<View style={styles.meta}>
											{row.owner ? (
												<PersonLabel name={row.owner} showName={false} size={18} />
											) : null}
											{row.due ? <DueLabel due={row.due} small /> : null}
										</View>
									</Pressable>
								)}
							</DatabaseRowMenu>
						)
					})}
					<Pressable
						accessibilityLabel={`New note${group.label ? ` in ${group.label}` : ""}`}
						accessibilityRole="button"
						onPress={() => onCreate(groupKey === null ? null : group)}
						style={({ pressed }) => [styles.add, { opacity: pressed ? 0.5 : 1 }]}
					>
						<SymbolIcon color={colors.secondaryLabel} name="plus" size={16} />
						<Text style={[styles.addLabel, { color: colors.secondaryLabel }]}>New</Text>
					</Pressable>
				</View>
			))}
		</ScrollView>
	)
}

const styles = StyleSheet.create({
	add: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		height: 44,
		paddingHorizontal: 6,
	},
	addLabel: {
		fontSize: IS_IOS ? 15 : 14,
		lineHeight: 20,
	},
	board: {
		alignItems: "flex-start",
		gap: 12,
		paddingHorizontal: 16,
		paddingVertical: 8,
	},
	card: {
		borderCurve: "continuous",
		borderRadius: 18,
		borderWidth: StyleSheet.hairlineWidth,
		gap: 10,
		overflow: "hidden",
		padding: 14,
	},
	cardTitle: {
		fontSize: IS_IOS ? 16 : 15,
		fontWeight: "500",
		lineHeight: 21,
	},
	column: {
		borderCurve: "continuous",
		borderRadius: 22,
		gap: 8,
		padding: 10,
		width: COLUMN_WIDTH,
	},
	columnHeader: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		paddingHorizontal: 4,
		paddingVertical: 6,
	},
	count: {
		fontSize: 13,
		fontVariant: ["tabular-nums"],
		lineHeight: 18,
	},
	meta: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
	},
})
