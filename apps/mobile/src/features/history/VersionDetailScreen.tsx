import { router, Stack, useLocalSearchParams } from "expo-router"
import { useState } from "react"
import { ActivityIndicator, Platform, ScrollView, StyleSheet, Text, View } from "react-native"
import MarkdownBlock from "@/components/ui/MarkdownBlock"
import { MARKDOWN_BLOCK_DOM, openMarkdownLink } from "@/components/ui/markdownBlockDom"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { SegmentedControl } from "@/components/ui/SegmentedControl"
import { toast } from "@/features/feedback/useToast"
import { useTextChanges } from "@/features/history/useTextChanges"
import { readParam, useVersionHistory } from "@/features/history/useVersionHistory"
import {
	copyVersionText,
	formatVersionMoment,
	openVersionAsCopy,
	restoreVersion,
	type VersionEntry,
	versionCopyName,
} from "@/features/history/versionHistoryAdapter"
import { openNote } from "@/features/navigation/routes"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { useThemeSheet } from "@/features/themes/themeSheet"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { TextChange } from "@/platform/noteVersions"

const IS_IOS = Platform.OS === "ios"
const MONO_FONT = Platform.select({ ios: "Menlo", default: "monospace" })

type DetailMode = "changes" | "full"

const MODE_OPTIONS: { label: string; value: DetailMode }[] = [
	{ label: "Changes", value: "changes" },
	{ label: "Full note", value: "full" },
]

function DiffLine({ row }: { row: TextChange }) {
	const { colors } = useMobileColors()
	if (row.type === "gap") {
		return (
			<View style={[styles.gap, { backgroundColor: colors.fill }]}>
				<Text style={[styles.gapText, { color: colors.secondaryLabel }]}>
					{`${row.count} unchanged ${row.count === 1 ? "line" : "lines"}`}
				</Text>
			</View>
		)
	}
	const isAdd = row.kind === "add"
	const isDel = row.kind === "del"
	const background = isAdd
		? colors.successBackground
		: isDel
			? colors.errorBackground
			: "transparent"
	const foreground = isAdd ? colors.successText : isDel ? colors.destructiveText : colors.label
	const highlight = isAdd ? colors.success : colors.destructive
	const onHighlight = isAdd ? colors.background : colors.onDestructive
	return (
		<View style={[styles.line, { backgroundColor: background }]}>
			<Text style={[styles.sign, { color: foreground }]}>{isAdd ? "+" : isDel ? "−" : " "}</Text>
			<Text style={[styles.lineText, { color: foreground }]}>
				{row.segments.map((segment, index) => (
					<Text
						key={index}
						style={
							segment.changed && (isAdd || isDel)
								? [
										styles.changed,
										{ backgroundColor: highlight, color: onHighlight },
										isDel ? styles.deleted : null,
									]
								: null
						}
					>
						{segment.text}
					</Text>
				))}
			</Text>
		</View>
	)
}

export function VersionDetailScreen() {
	useHideTabBar()
	const { colors } = useMobileColors()
	const themeSheet = useThemeSheet()
	const params = useLocalSearchParams<{
		filePath?: string | string[]
		versionId?: string | string[]
	}>()
	const filePath = readParam(params.filePath)
	const versionId = readParam(params.versionId)
	const { history } = useVersionHistory(filePath)
	const [mode, setMode] = useState<DetailMode>("changes")

	const version: VersionEntry | undefined = history?.versions.find(
		(entry) => entry.id === versionId,
	)
	const changes = useTextChanges(version?.previousContent ?? null, version?.content ?? null)
	const noteName = history?.noteName ?? ""
	const subtitle = version ? `${version.who} · ${formatVersionMoment(version.timestamp)}` : ""

	const handleCopy = () => {
		if (!version) return
		void copyVersionText(version).then(() => toast("Copied"))
	}

	const handleOpenCopy = () => {
		if (!version) return
		void openVersionAsCopy(filePath, noteName, version).then((createdPath) => {
			toast(`Opened "${versionCopyName(noteName, version)}" as a new note`)
			openNote(createdPath)
		})
	}

	const handleRestore = () => {
		if (!version || version.isCurrent) return
		void restoreVersion(filePath, version).then(() => {
			toast(`Restored ${version.title}. The text you had is kept as a new version.`)
			if (router.canGoBack()) router.back()
		})
	}

	const restoreDisabled = !version || version.isCurrent

	return (
		<>
			<Stack.Screen
				options={{
					headerLargeTitleEnabled: false,
					title: version?.title ?? "Version",
					headerRight: IS_IOS
						? undefined
						: () => (
								<NativeMenu
									accessibilityLabel="Version actions"
									groups={[
										[
											{
												disabled: restoreDisabled,
												icon: { name: "history", sf: "clock.arrow.circlepath" },
												key: "restore",
												label: "Restore this version",
												onPress: handleRestore,
											},
										],
										[
											{
												icon: { name: "copy", sf: "doc.on.doc" },
												key: "copy",
												label: "Copy text",
												onPress: handleCopy,
											},
											{
												icon: { name: "file-plus", sf: "doc.badge.plus" },
												key: "open-copy",
												label: "Open as copy",
												onPress: handleOpenCopy,
											},
										],
									]}
									icon={{ name: "more-horizontal", sf: "ellipsis" }}
								/>
							),
				}}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Menu accessibilityLabel="More" icon="ellipsis">
						<Stack.Toolbar.MenuAction icon="doc.on.doc" onPress={handleCopy}>
							Copy text
						</Stack.Toolbar.MenuAction>
						<Stack.Toolbar.MenuAction icon="doc.badge.plus" onPress={handleOpenCopy}>
							Open as copy
						</Stack.Toolbar.MenuAction>
					</Stack.Toolbar.Menu>
					<Stack.Toolbar.Button disabled={restoreDisabled} onPress={handleRestore} variant="done">
						Restore
					</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
			<ScrollView
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				style={{ backgroundColor: colors.groupedBackground }}
			>
				{!version ? (
					<ActivityIndicator color={colors.tint} style={styles.loading} />
				) : (
					<>
						<Text style={[styles.subtitle, { color: colors.secondaryLabel }]}>{subtitle}</Text>
						<SegmentedControl
							accessibilityLabel="Show"
							onChange={setMode}
							options={MODE_OPTIONS}
							style={styles.segmented}
							value={mode}
						/>
						{mode === "changes" ? (
							<View style={[styles.diff, { backgroundColor: colors.cell }]}>
								{changes?.map((row, index) => (
									<DiffLine key={index} row={row} />
								))}
							</View>
						) : (
							<View style={[styles.full, { backgroundColor: colors.cell }]}>
								<MarkdownBlock
									content={version.content}
									dom={MARKDOWN_BLOCK_DOM}
									onLinkPress={openMarkdownLink}
									themeSheet={themeSheet}
								/>
							</View>
						)}
					</>
				)}
			</ScrollView>
		</>
	)
}

const styles = StyleSheet.create({
	changed: {
		borderRadius: 3,
	},
	content: {
		paddingBottom: 40,
	},
	deleted: {
		textDecorationLine: "line-through",
	},
	diff: {
		borderCurve: "continuous",
		borderRadius: IS_IOS ? 20 : 16,
		marginHorizontal: 16,
		marginTop: 16,
		overflow: "hidden",
		paddingVertical: 6,
	},
	full: {
		borderCurve: "continuous",
		borderRadius: IS_IOS ? 20 : 16,
		marginHorizontal: 16,
		marginTop: 16,
		overflow: "hidden",
		padding: 12,
	},
	gap: {
		marginVertical: 4,
		paddingHorizontal: 12,
		paddingVertical: 4,
	},
	gapText: {
		fontSize: 12,
		lineHeight: 16,
	},
	line: {
		flexDirection: "row",
		gap: 8,
		paddingHorizontal: 12,
		paddingVertical: 3,
	},
	lineText: {
		flex: 1,
		fontFamily: MONO_FONT,
		fontSize: 13,
		lineHeight: 20,
	},
	loading: {
		marginTop: 32,
	},
	segmented: {
		marginHorizontal: 16,
		marginTop: 12,
	},
	sign: {
		fontFamily: MONO_FONT,
		fontSize: 13,
		lineHeight: 20,
		width: 12,
	},
	subtitle: {
		fontSize: 13,
		lineHeight: 18,
		marginHorizontal: 20,
		marginTop: 8,
	},
})
