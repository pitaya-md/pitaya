import { Platform, Pressable, StyleSheet, Text, View } from "react-native"

import { executeCommand } from "@/commands"
import { SymbolIcon, type SymbolName } from "@/components/ui/Symbol"
import { useSharedItems } from "@/features/capture/sharedItems"
import { useVaultDisplayName } from "@/features/file-explorer/vaultDisplayName"
import { presentSheet } from "@/features/navigation/routes"
import { useTodayBadge } from "@/features/navigation/useTodayBadge"
import { useSyncConflictCount, useSyncStatusPresentation } from "@/features/sync/syncStatus"
import { useMobileColors } from "@/hooks/useMobileColors"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useSyncStore } from "@/stores/syncStore"
import { formatLastSyncedAt } from "@/sync/presentation"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"

function openVaultSwitcher(): void {
	triggerSelectionHaptic()
	presentSheet("vault-switcher")
}

function VaultTitle() {
	const { colors } = useMobileColors()
	const name = useVaultDisplayName()
	return (
		<Pressable
			accessibilityHint="Opens the vault switcher"
			accessibilityLabel={`${name}, switch vault`}
			accessibilityRole="button"
			onPress={openVaultSwitcher}
			style={({ pressed }) => [styles.titleRow, { opacity: pressed ? 0.6 : 1 }]}
		>
			<Text numberOfLines={1} style={[styles.title, { color: colors.label }]}>
				{name}
			</Text>
			<SymbolIcon
				color={colors.tertiaryLabel}
				name="caret-up-down"
				size={IS_IOS ? 16 : 22}
			/>
		</Pressable>
	)
}

function useSyncLine(now: number): { label: string; warning: boolean } {
	const linked = useRemoteVaultStore((state) => state.linkedVaultId !== null)
	const enabled = useRemoteVaultStore((state) => state.syncConfig.enabled)
	const lastSyncedAt = useSyncStore((state) => state.lastSyncedAt)
	const conflictCount = useSyncConflictCount()
	const status = useSyncStatusPresentation()
	if (!linked) return { label: "On this device only", warning: false }
	if (conflictCount > 0) {
		const label =
			conflictCount === 1 ? "1 conflict to review" : `${conflictCount} conflicts to review`
		return { label, warning: true }
	}
	if (!enabled) return { label: "Sync is paused", warning: false }
	if (status.kind !== "synced") return { label: status.label, warning: status.kind === "error" }
	if (!lastSyncedAt) return { label: status.label, warning: false }
	return {
		label: `Synced ${formatLastSyncedAt(lastSyncedAt, () => now).toLowerCase()}`,
		warning: false,
	}
}

function SyncLine({ now }: { now: number }) {
	const { colors } = useMobileColors()
	const line = useSyncLine(now)
	return (
		<Pressable
			accessibilityHint="Opens sync"
			accessibilityRole="button"
			hitSlop={{ bottom: 10, top: 6 }}
			onPress={() => presentSheet("sync")}
			style={({ pressed }) => [styles.syncLine, { opacity: pressed ? 0.6 : 1 }]}
		>
			<Text
				numberOfLines={1}
				style={[
					styles.syncText,
					{ color: line.warning ? colors.warningText : colors.tertiaryLabel },
				]}
			>
				{line.label}
			</Text>
		</Pressable>
	)
}

function HomeTile({
	count,
	icon,
	label,
	onPress,
}: {
	count?: string
	icon: SymbolName
	label: string
	onPress: () => void
}) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityRole="button"
			onPress={onPress}
			style={({ pressed }) => [
				styles.tile,
				{ backgroundColor: pressed ? colors.hover : colors.cell },
			]}
		>
			<SymbolIcon color={colors.tintFill} name={icon.name} size={22} />
			<Text numberOfLines={1} style={[styles.tileLabel, { color: colors.label }]}>
				{label}
			</Text>
			{count ? <Text style={[styles.tileCount, { color: colors.label }]}>{count}</Text> : null}
		</Pressable>
	)
}

export function HomeTop({ now }: { now: number }) {
	const taskCount = useTodayBadge()
	const waiting = useSharedItems((state) => state.items.length)
	return (
		<View style={styles.root}>
			<VaultTitle />
			<SyncLine now={now} />
			<View style={styles.tiles}>
				<HomeTile
					count={taskCount}
					icon={{ name: "circle-check", sf: "checkmark.circle" }}
					label="Today"
					onPress={() => executeCommand("view.tasks", { source: "menu" })}
				/>
				<HomeTile
					icon={{ name: "calendar", sf: "calendar" }}
					label="Daily note"
					onPress={() => executeCommand("navigate.daily-note", { source: "menu" })}
				/>
			</View>
			{waiting > 0 ? (
				<View style={styles.waiting}>
					<HomeTile
						count={String(waiting)}
						icon={{ name: "download", sf: "square.and.arrow.down" }}
						label="Shared, not saved yet"
						onPress={() => presentSheet("save-shared")}
					/>
				</View>
			) : null}
		</View>
	)
}

const styles = StyleSheet.create({
	root: {
		paddingHorizontal: 16,
	},
	syncLine: {
		alignSelf: "flex-start",
		marginHorizontal: 4,
	},
	syncText: {
		fontSize: 15,
		lineHeight: 20,
	},
	tile: {
		alignItems: "center",
		borderCurve: "continuous",
		borderRadius: 18,
		flex: 1,
		flexDirection: "row",
		gap: 10,
		minHeight: 50,
		paddingHorizontal: 14,
		paddingVertical: 12,
	},
	tileCount: {
		fontSize: 16,
		fontVariant: ["tabular-nums"],
		fontWeight: "600",
		lineHeight: 22,
	},
	tileLabel: {
		flex: 1,
		fontSize: 16,
		fontWeight: "500",
		lineHeight: 22,
	},
	tiles: {
		flexDirection: "row",
		gap: 10,
		marginTop: 16,
	},
	title: {
		flexShrink: 1,
		fontSize: 34,
		fontWeight: "700",
		lineHeight: 41,
	},
	waiting: {
		flexDirection: "row",
		marginTop: 10,
	},
	titleRow: {
		alignItems: "center",
		alignSelf: "flex-start",
		flexDirection: "row",
		gap: 8,
		marginHorizontal: 4,
	},
})
