import { addMonths } from "@/utils/isoDate"
import { useMemo, useState } from "react"
import { Platform, Pressable, StyleSheet, Text, View } from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { GroupedList, GroupedRow, GroupedSectionHeader } from "@/components/ui/GroupedList"
import { formatMonthTitle, MiniCalendar } from "@/components/ui/MiniCalendar"
import { OptionPill } from "@/features/database/DatabaseCells"
import { DatabaseRowMenu } from "@/features/database/DatabaseRowMenu"
import { firstName, formatDayHeading } from "@/features/database/databaseFormat"
import type { OpenDatabase } from "@/features/database/useDatabase"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { DatabaseRow } from "@/platform/databases"
import { toLocalDate } from "@/platform/tasks"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"

function CalendarRow({
	database,
	row,
	showOwner,
}: {
	database: OpenDatabase
	row: DatabaseRow
	showOwner: boolean
}) {
	const owner = showOwner ? row.owner : null
	return (
		<DatabaseRowMenu database={database} row={row}>
			{(handlers) => (
				<GroupedRow
					onLongPress={handlers.onLongPress}
					onPress={handlers.onPress}
					subtitle={owner ? firstName(owner) : undefined}
					title={row.title}
					trailing={row.status ? <OptionPill option={row.status} /> : undefined}
				/>
			)}
		</DatabaseRowMenu>
	)
}

export function DatabaseCalendarView({ database }: { database: OpenDatabase }) {
	const { colors } = useMobileColors()
	const { days, rows, undated } = database.page
	const [today] = useState(() => toLocalDate(new Date()))
	const [month, setMonth] = useState(today)
	const [selected, setSelected] = useState(today)
	const marks = useMemo(
		() => Object.fromEntries(days.map(({ day, rows }) => [day, rows.length])),
		[days],
	)
	const dayRows = days.find(({ day }) => day === selected)?.rows ?? []
	const title = formatMonthTitle(month)

	function changeMonth(delta: number) {
		triggerSelectionHaptic()
		setMonth(addMonths(month, delta, 1))
	}

	return (
		<View>
			<View style={styles.header}>
				<Text style={[styles.title, { color: colors.label }]}>{title}</Text>
				<View style={styles.nav}>
					<Pressable
						accessibilityRole="button"
						hitSlop={6}
						onPress={() => {
							setMonth(today)
							setSelected(today)
						}}
						style={({ pressed }) => [styles.todayButton, { opacity: pressed ? 0.5 : 1 }]}
					>
						<Text style={[styles.todayLabel, { color: colors.tint }]}>Today</Text>
					</Pressable>
					<Pressable
						accessibilityLabel="Previous month"
						hitSlop={6}
						onPress={() => changeMonth(-1)}
						style={styles.navButton}
					>
						<SymbolIcon
							color={colors.tint}
							name="chevron-left"
							size={20}
						/>
					</Pressable>
					<Pressable
						accessibilityLabel="Next month"
						hitSlop={6}
						onPress={() => changeMonth(1)}
						style={styles.navButton}
					>
						<SymbolIcon
							color={colors.tint}
							name="chevron-right"
							size={20}
						/>
					</Pressable>
				</View>
			</View>
			<View style={styles.grid}>
				<MiniCalendar
					accessibilityLabel={title}
					marks={marks}
					month={month}
					onSelectDate={(date) => {
						triggerSelectionHaptic()
						setSelected(date)
					}}
					rows={6}
					selected={selected}
					showHeader={false}
					today={today}
					weekStart="monday"
				/>
			</View>
			<GroupedSectionHeader>{formatDayHeading(selected)}</GroupedSectionHeader>
			<GroupedList>
				{dayRows.length > 0 ? (
					dayRows.map((place) => rows[place]).map((row) => (
						<CalendarRow key={row.path} database={database} row={row} showOwner />
					))
				) : (
					<GroupedRow title="Nothing due this day" />
				)}
			</GroupedList>
			{undated.length > 0 ? (
				<>
					<GroupedSectionHeader>{`No due date · ${undated.length}`}</GroupedSectionHeader>
					<GroupedList>
						{undated.map((place) => rows[place]).map((row) => (
							<CalendarRow key={row.path} database={database} row={row} showOwner={false} />
						))}
					</GroupedList>
				</>
			) : null}
		</View>
	)
}

const styles = StyleSheet.create({
	grid: {
		paddingHorizontal: 12,
	},
	header: {
		alignItems: "center",
		flexDirection: "row",
		justifyContent: "space-between",
		paddingLeft: 20,
		paddingRight: 12,
		paddingVertical: 4,
	},
	nav: {
		alignItems: "center",
		flexDirection: "row",
		gap: 2,
	},
	navButton: {
		alignItems: "center",
		height: 44,
		justifyContent: "center",
		width: 40,
	},
	title: {
		fontSize: IS_IOS ? 20 : 22,
		fontWeight: IS_IOS ? "600" : "400",
		lineHeight: 28,
	},
	todayButton: {
		paddingHorizontal: 10,
		paddingVertical: 8,
	},
	todayLabel: {
		fontSize: IS_IOS ? 17 : 14,
		fontWeight: IS_IOS ? "400" : "500",
		lineHeight: 22,
	},
})
