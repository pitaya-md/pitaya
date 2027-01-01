import { getBaseName } from "@pitaya/core"
import { useState } from "react"
import {
	Animated,
	Platform,
	Pressable,
	StyleSheet,
	Text,
	useWindowDimensions,
	View,
} from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { Avatar } from "@/components/ui/Avatar"
import { DatabaseCellValue, OptionPill } from "@/features/database/DatabaseCells"
import { columnWidth, firstName } from "@/features/database/databaseFormat"
import { DatabaseRowMenu } from "@/features/database/DatabaseRowMenu"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { DatabaseGroup, DatabasePage, DatabaseRow } from "@/platform/databases"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"
const NAME_WIDTH = 172
const ROW_HEIGHT = 48
const HEADER_HEIGHT = 36

export interface DatabaseCollectionProps {
	collapsed: ReadonlySet<string>
	database: OpenDatabase
	onCreate: (group: DatabaseGroup | null) => void
	onToggleGroup: (key: string) => void
}

export function GroupLabel({ group }: { group: DatabaseGroup }) {
	const { colors } = useMobileColors()
	if (group.option) {
		return (
			<View>
				<OptionPill option={group.option} />
			</View>
		)
	}
	if (group.person !== null) {
		return (
			<View style={styles.groupPerson}>
				<Avatar name={group.person} size={18} />
				<Text style={[styles.groupLabel, { color: colors.label }]}>{firstName(group.person)}</Text>
			</View>
		)
	}
	return (
		<Text style={[styles.groupLabel, { color: colors.label }]}>{group.label || "All notes"}</Text>
	)
}

interface TableColumn {
	key: string
	name: string
	/** Among the cells of a row. */
	place: number
	width: number
}

/** The headings of the groups already say what the column of the group would. */
function tableColumns({ columns, group }: DatabasePage): TableColumn[] {
	return columns
		.map((column, place) => ({
			key: column.key,
			name: column.name,
			place,
			width: columnWidth(column),
		}))
		.filter(({ key }) => key !== group)
}

function TableRow({
	columns,
	database,
	row,
	scrollX,
}: {
	columns: TableColumn[]
	database: OpenDatabase
	row: DatabaseRow
	scrollX: Animated.Value
}) {
	const { colors } = useMobileColors()
	return (
		<DatabaseRowMenu database={database} row={row}>
			{(handlers) => (
				<Pressable
					accessibilityRole="button"
					android_ripple={{ color: colors.hover }}
					onLongPress={handlers.onLongPress}
					onPress={handlers.onPress}
					style={[
						styles.row,
						{ backgroundColor: colors.background, borderBottomColor: colors.separator },
					]}
				>
					<Animated.View
						style={[
							styles.nameCell,
							{ backgroundColor: colors.background, transform: [{ translateX: scrollX }] },
						]}
					>
						<Text numberOfLines={1} style={[styles.nameText, { color: colors.label }]}>
							{row.title}
						</Text>
					</Animated.View>
					{columns.map(({ key, place, width }) => (
						<View key={key} style={[styles.cell, { width }]}>
							<DatabaseCellValue cell={row.cells[place]} />
						</View>
					))}
				</Pressable>
			)}
		</DatabaseRowMenu>
	)
}

export function DatabaseTableView({
	collapsed,
	database,
	onCreate,
	onToggleGroup,
}: DatabaseCollectionProps) {
	const { colors } = useMobileColors()
	const { width: windowWidth } = useWindowDimensions()
	const [scrollX] = useState(() => new Animated.Value(0))
	const { page } = database
	const { group: groupKey, rows, sort } = page
	const grouped = groupKey !== null
	const columns = tableColumns(page)
	const tableWidth = Math.max(
		windowWidth,
		NAME_WIDTH + columns.reduce((sum, { width }) => sum + width, 0),
	)
	const groups = grouped ? page.groups.filter((group) => group.rows.length > 0) : page.groups
	const sticky = { transform: [{ translateX: scrollX }] }
	const stickyWidth = { width: windowWidth }

	return (
		<Animated.ScrollView
			horizontal
			onScroll={Animated.event([{ nativeEvent: { contentOffset: { x: scrollX } } }], {
				useNativeDriver: true,
			})}
			scrollEventThrottle={16}
			showsHorizontalScrollIndicator={false}
		>
			<View accessibilityLabel={getBaseName(database.folderPath)} style={{ width: tableWidth }}>
				<View
					style={[
						styles.row,
						styles.header,
						{ backgroundColor: colors.background, borderBottomColor: colors.separator },
					]}
				>
					<Animated.View
						style={[
							styles.nameCell,
							sticky,
							{ backgroundColor: colors.background, height: HEADER_HEIGHT },
						]}
					>
						<Text style={[styles.headerText, { color: colors.secondaryLabel }]}>Name</Text>
					</Animated.View>
					{columns.map(({ key, name, width }) => {
						const sorted = sort?.key === key
						return (
							<Pressable
								accessibilityLabel={`Sort by ${name}`}
								accessibilityRole="button"
								key={key}
								onPress={() => {
									triggerSelectionHaptic()
									database.cycleSort(key)
								}}
								style={[styles.cell, { height: HEADER_HEIGHT, width }]}
							>
								<Text
									numberOfLines={1}
									style={[
										styles.headerText,
										{ color: sorted ? colors.tint : colors.secondaryLabel },
									]}
								>
									{sorted ? `${name} ${sort?.isDescending ? "↓" : "↑"}` : name}
								</Text>
							</Pressable>
						)
					})}
				</View>
				{groups.map((group) => {
					const isCollapsed = collapsed.has(group.id)
					return (
						<View key={group.id}>
							{grouped ? (
								<Animated.View
									style={[
										sticky,
										stickyWidth,
										styles.groupHeader,
										{ backgroundColor: colors.background },
									]}
								>
									<Pressable
										accessibilityRole="button"
										accessibilityState={{ expanded: !isCollapsed }}
										onPress={() => {
											triggerSelectionHaptic()
											onToggleGroup(group.id)
										}}
										style={styles.groupToggle}
									>
										<SymbolIcon
											color={colors.secondaryLabel}
											name={isCollapsed ? "chevron-right" : "chevron-down"}
											size={16}
										/>
										<GroupLabel group={group} />
										<Text style={[styles.groupCount, { color: colors.secondaryLabel }]}>
											{group.rows.length}
										</Text>
									</Pressable>
									<Pressable
										accessibilityLabel={`New note in ${group.label || "this group"}`}
										accessibilityRole="button"
										onPress={() => onCreate(group)}
										style={({ pressed }) => [styles.groupAdd, { opacity: pressed ? 0.5 : 1 }]}
									>
										<SymbolIcon color={colors.secondaryLabel} name="plus" size={18} />
									</Pressable>
								</Animated.View>
							) : null}
							{isCollapsed
								? null
								: group.rows.map((place) => rows[place]).map((row) => (
										<TableRow
											columns={columns}
											key={row.path}
											database={database}
											row={row}
											scrollX={scrollX}
										/>
									))}
							{grouped ? null : (
								<Animated.View style={[sticky, stickyWidth]}>
									<Pressable
										accessibilityLabel="New note"
										accessibilityRole="button"
										onPress={() => onCreate(null)}
										style={({ pressed }) => [styles.addRow, { opacity: pressed ? 0.5 : 1 }]}
									>
										<SymbolIcon color={colors.secondaryLabel} name="plus" size={16} />
										<Text style={[styles.addLabel, { color: colors.secondaryLabel }]}>New</Text>
									</Pressable>
								</Animated.View>
							)}
						</View>
					)
				})}
			</View>
		</Animated.ScrollView>
	)
}

const styles = StyleSheet.create({
	addLabel: {
		fontSize: IS_IOS ? 15 : 14,
		lineHeight: 20,
	},
	addRow: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		height: 44,
		paddingLeft: 20,
	},
	cell: {
		height: ROW_HEIGHT,
		justifyContent: "center",
		paddingHorizontal: 10,
	},
	groupCount: {
		fontSize: 13,
		fontVariant: ["tabular-nums"],
		lineHeight: 18,
	},
	groupAdd: {
		alignItems: "center",
		height: 48,
		justifyContent: "center",
		width: 56,
	},
	groupHeader: {
		flexDirection: "row",
		height: 48,
		marginTop: 8,
	},
	groupToggle: {
		alignItems: "center",
		flex: 1,
		flexDirection: "row",
		gap: 8,
		paddingLeft: 20,
	},
	groupLabel: {
		fontSize: IS_IOS ? 15 : 14,
		fontWeight: "600",
		lineHeight: 20,
	},
	groupPerson: {
		alignItems: "center",
		flexDirection: "row",
		gap: 6,
	},
	header: {
		height: HEADER_HEIGHT,
	},
	headerText: {
		fontSize: 13,
		fontWeight: "600",
		lineHeight: 18,
	},
	nameCell: {
		height: ROW_HEIGHT,
		justifyContent: "center",
		paddingLeft: 20,
		paddingRight: 10,
		width: NAME_WIDTH,
		zIndex: 1,
	},
	nameText: {
		fontSize: IS_IOS ? 17 : 16,
		fontWeight: "500",
		lineHeight: 22,
	},
	row: {
		borderBottomWidth: StyleSheet.hairlineWidth,
		flexDirection: "row",
	},
})
