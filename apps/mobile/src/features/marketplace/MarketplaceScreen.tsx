import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"
import {
	ActivityIndicator,
	Platform,
	Pressable,
	RefreshControl,
	SectionList,
	StyleSheet,
	Text,
	View,
} from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { GroupedSectionHeader } from "@/components/ui/GroupedList"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import { SearchBar } from "@/components/ui/SearchBar"
import { SegmentedControl } from "@/components/ui/SegmentedControl"
import { SymbolIcon, type SymbolName } from "@/components/ui/Symbol"
import {
	isTemplateInVault,
	listTemplates,
	matchesTemplateKind,
	type TemplateKindFilter,
	templateMeta,
	useMarketplaceExtras,
} from "@/features/marketplace/marketplaceAdapter"
import type { MarketplaceTemplate } from "@/features/marketplace/marketplaceFixtures"
import { openMarketplaceEntry } from "@/features/marketplace/marketplaceNavigation"
import {
	openMarketplaceList,
	refreshMarketplace,
	useMarketplace,
	useMarketplaceAnswer,
} from "@/features/marketplace/marketplaceStore"
import { useMobileColors } from "@/hooks/useMobileColors"
import type {
	MarketplaceGroup,
	MarketplaceItem,
	MarketplaceKind,
	MarketplaceOrder,
} from "../../../modules/pitaya-core"
import { useSettings } from "@/features/settings/useSettings"

const IS_IOS = Platform.OS === "ios"
const ARTWORK_SIZE = 40

type MarketTab = "plugins" | "themes" | "templates"

const TAB_OPTIONS: { label: string; value: MarketTab }[] = [
	{ label: "Plugins", value: "plugins" },
	{ label: "Themes", value: "themes" },
	{ label: "Templates", value: "templates" },
]

const KIND_OPTIONS: { label: string; value: TemplateKindFilter }[] = [
	{ label: "All templates", value: "all" },
	{ label: "Notes", value: "note" },
	{ label: "Databases", value: "database" },
]

const ORDER_OPTIONS: { label: string; value: MarketplaceOrder }[] = [
	{ label: "Most downloaded", value: "downloads" },
	{ label: "Recently updated", value: "recent" },
	{ label: "Name", value: "name" },
]

const GROUP_LABELS: Record<MarketplaceGroup["kind"], string> = {
	updates: "Updates",
	installed: "Installed",
	available: "Discover",
}

const PLUGIN_ICON: SymbolName = { name: "puzzle", sf: "puzzlepiece.extension" }
const THEME_ICON: SymbolName = { name: "palette", sf: "paintpalette" }
const NOTE_ICON: SymbolName = { name: "file-text", sf: "doc.text" }
const DATABASE_ICON: SymbolName = { name: "table", sf: "tablecells" }

interface MarketRow {
	key: string
	title: string
	meta: string
	icon: SymbolName
	status?: string
	statusTint?: boolean
	onPress: () => void
}

interface MarketSection {
	key: string
	label: string
	data: MarketRow[]
}

function isMarketTab(value: string | undefined): value is MarketTab {
	return value === "plugins" || value === "themes" || value === "templates"
}

function matchesQuery(query: string, ...values: string[]): boolean {
	const normalized = query.trim().toLowerCase()
	return !normalized || values.some((value) => value.toLowerCase().includes(normalized))
}

function Artwork({ icon }: { icon: SymbolName }) {
	const { colors } = useMobileColors()
	return (
		<View style={[styles.artwork, { backgroundColor: colors.accentSubtle }]}>
			<SymbolIcon color={colors.tint} name={icon.name} size={22} />
		</View>
	)
}

function toItemRow(
	kind: MarketplaceKind,
	group: MarketplaceGroup["kind"],
	item: MarketplaceItem,
	usedTheme: string,
): MarketRow {
	const { installed, listing } = item
	const isUsed = installed?.theme === usedTheme
	const downloads = listing?.downloads ?? 0
	const meta = [
		item.author,
		installed?.version,
		downloads > 0
			? `${downloads.toLocaleString()} ${downloads === 1 ? "download" : "downloads"}`
			: "",
	]
	const status = {
		updates: "Update",
		installed: isUsed ? "In use" : "Installed",
		available: undefined,
	}[group]
	return {
		key: item.id,
		title: item.name,
		meta: meta.filter(Boolean).join(" · "),
		icon: kind === "plugin" ? PLUGIN_ICON : THEME_ICON,
		status: item.refusal ? "Not available" : status,
		statusTint: !item.refusal && (group === "updates" || isUsed),
		onPress: () => openMarketplaceEntry(item.id, kind),
	}
}

function Row({ first, last, row }: { first: boolean; last: boolean; row: MarketRow }) {
	const { colors } = useMobileColors()
	return (
		<View
			style={[
				styles.cell,
				{ backgroundColor: colors.cell },
				first ? styles.cellFirst : null,
				last ? styles.cellLast : null,
				!IS_IOS && !last ? styles.m3Gap : null,
			]}
		>
			<Pressable
				accessibilityRole="button"
				android_ripple={{ color: colors.hover }}
				onPress={row.onPress}
				style={({ pressed }) => [
					styles.row,
					{ backgroundColor: pressed && IS_IOS ? colors.hover : "transparent" },
				]}
			>
				<Artwork icon={row.icon} />
				<View style={styles.rowBody}>
					<Text numberOfLines={1} style={[styles.title, { color: colors.label }]}>
						{row.title}
					</Text>
					<Text numberOfLines={1} style={[styles.meta, { color: colors.secondaryLabel }]}>
						{row.meta}
					</Text>
				</View>
				{row.status ? (
					<Text
						style={[styles.status, { color: row.statusTint ? colors.tint : colors.secondaryLabel }]}
					>
						{row.status}
					</Text>
				) : null}
				{IS_IOS ? <SymbolIcon color={colors.tertiaryLabel} name="chevron-right" size={13} /> : null}
			</Pressable>
			{IS_IOS && !last ? (
				<View style={[styles.separator, { backgroundColor: colors.separator }]} />
			) : null}
		</View>
	)
}

function MarketplaceMenu({ groups }: { groups: MenuGroup[] }) {
	if (!IS_IOS) {
		return (
			<Stack.Screen
				options={{
					headerRight: () => (
						<NativeMenu
							accessibilityLabel="Filter and sort"
							groups={groups}
							icon={{ name: "list-filter", sf: "line.3.horizontal.decrease.circle" }}
						/>
					),
				}}
			/>
		)
	}
	return (
		<Stack.Toolbar placement="right">
			<Stack.Toolbar.Menu
				accessibilityLabel="Filter and sort"
				icon="line.3.horizontal.decrease.circle"
				title="Filter and sort"
			>
				{groups.map((group) => (
					<Stack.Toolbar.Menu inline key={group[0]?.key ?? "group"}>
						{group.map((item) => (
							<Stack.Toolbar.MenuAction
								icon={item.icon?.sf}
								isOn={item.checked}
								key={item.key}
								onPress={item.onPress}
							>
								{item.label}
							</Stack.Toolbar.MenuAction>
						))}
					</Stack.Toolbar.Menu>
				))}
			</Stack.Toolbar.Menu>
		</Stack.Toolbar>
	)
}

export function MarketplaceScreen() {
	const params = useLocalSearchParams<{ tab?: string }>()
	const { colors } = useMobileColors()
	const [tab, setTab] = useState<MarketTab>(isMarketTab(params.tab) ? params.tab : "plugins")
	const [query, setQuery] = useState("")
	const [kind, setKind] = useState<TemplateKindFilter>("all")
	const [installedOnly, setInstalledOnly] = useState(false)
	const [order, setOrder] = useState<MarketplaceOrder>("downloads")
	const [refreshing, setRefreshing] = useState(false)
	const usedTheme = useSettings((settings) => settings.appearance.theme)
	const { hasList, isAvailable, problem } = useMarketplace()
	const itemKind: MarketplaceKind = tab === "themes" ? "theme" : "plugin"
	const key = `${itemKind} ${order} ${query}`
	const answer = useMarketplaceAnswer(key, async (core, vault) => ({
		groups: await core.browseMarketplace(vault, itemKind, query, order),
		kind: itemKind,
	}))
	const groups = answer?.value.kind === itemKind ? answer.value.groups : null
	const extras = useMarketplaceExtras()

	useEffect(() => {
		void openMarketplaceList()
	}, [])

	const handleRefresh = () => {
		setRefreshing(true)
		void refreshMarketplace().finally(() => setRefreshing(false))
	}

	const itemSections = (): MarketSection[] =>
		(groups ?? [])
			.filter((group) => !installedOnly || group.kind !== "available")
			.map((group) => ({
				key: group.kind,
				label: GROUP_LABELS[group.kind],
				data: group.items.map((item) => toItemRow(itemKind, group.kind, item, usedTheme)),
			}))

	const templateRow = (template: MarketplaceTemplate): MarketRow => ({
		key: template.id,
		title: template.name,
		meta: templateMeta(template),
		icon: template.isDatabase ? DATABASE_ICON : NOTE_ICON,
		status: template.group !== "team" && isTemplateInVault(extras, template) ? "Added" : undefined,
		onPress: () => openMarketplaceEntry(template.id, "template"),
	})

	const templateSections = (): MarketSection[] => {
		const templates = listTemplates().filter(
			(template) =>
				matchesTemplateKind(template, kind) && matchesQuery(query, template.name, template.author),
		)
		return [
			{
				key: "team",
				label: "From your team",
				data: templates.filter((template) => template.group === "team").map(templateRow),
			},
			{
				key: "vault",
				label: "In this vault",
				data: templates
					.filter((template) => template.group !== "team" && isTemplateInVault(extras, template))
					.map(templateRow),
			},
			{
				key: "market",
				label: "Marketplace",
				data: templates
					.filter((template) => template.group === "market" && !isTemplateInVault(extras, template))
					.map(templateRow),
			},
		].filter((section) => section.data.length > 0)
	}

	const sections = tab === "templates" ? templateSections() : itemSections()

	const menuGroups: MenuGroup[] =
		tab !== "templates"
			? [
					[
						{
							key: "installed-only",
							label: "Installed only",
							checked: installedOnly,
							onPress: () => setInstalledOnly(!installedOnly),
						},
					],
					ORDER_OPTIONS.map((option) => ({
						key: `sort-${option.value}`,
						label: option.label,
						checked: order === option.value,
						onPress: () => setOrder(option.value),
					})),
				]
			: [
					KIND_OPTIONS.map((option) => ({
						key: `kind-${option.value}`,
						label: option.label,
						checked: kind === option.value,
						onPress: () => setKind(option.value),
					})),
				]

	const usesList = tab !== "templates"
	const isLoading = usesList && isAvailable && (!groups || (!hasList && !problem))
	const failure = !usesList || hasList ? null : isAvailable ? problem : "Expo Go does not have it."

	return (
		<>
			<SearchBar
				autoCapitalize="none"
				hideWhenScrolling={false}
				onCancelButtonPress={() => setQuery("")}
				onChangeText={(event) => setQuery(event.nativeEvent.text)}
				placeholder={`Search ${tab}`}
			/>
			<MarketplaceMenu groups={menuGroups} />
			<SectionList
				contentContainerStyle={styles.content}
				contentInsetAdjustmentBehavior="automatic"
				keyboardDismissMode="on-drag"
				keyExtractor={(row) => row.key}
				ListEmptyComponent={
					isLoading ? (
						<ActivityIndicator color={colors.tint} style={styles.loading} />
					) : (
						<EmptyState
							description={failure ?? undefined}
							icon={{ name: "search", sf: "magnifyingglass" }}
							title={failure ? `Unable to load ${tab}` : "No results"}
						/>
					)
				}
				ListHeaderComponent={
					<SegmentedControl
						accessibilityLabel="Marketplace sections"
						onChange={setTab}
						options={TAB_OPTIONS}
						style={styles.segmented}
						value={tab}
					/>
				}
				refreshControl={
					usesList && isAvailable ? (
						<RefreshControl onRefresh={handleRefresh} refreshing={refreshing} />
					) : undefined
				}
				renderItem={({ index, item, section }) => (
					<Row first={index === 0} last={index === section.data.length - 1} row={item} />
				)}
				renderSectionHeader={({ section }) => (
					<GroupedSectionHeader>
						{IS_IOS ? section.label.toUpperCase() : section.label}
					</GroupedSectionHeader>
				)}
				sections={sections}
				stickySectionHeadersEnabled={false}
				style={{ backgroundColor: colors.groupedBackground }}
			/>
		</>
	)
}

const styles = StyleSheet.create({
	artwork: {
		alignItems: "center",
		borderCurve: "continuous",
		borderRadius: 10,
		height: ARTWORK_SIZE,
		justifyContent: "center",
		overflow: "hidden",
		width: ARTWORK_SIZE,
	},
	cell: {
		borderCurve: "continuous",
		marginHorizontal: 16,
		overflow: "hidden",
	},
	cellFirst: {
		borderTopLeftRadius: IS_IOS ? 26 : 20,
		borderTopRightRadius: IS_IOS ? 26 : 20,
	},
	cellLast: {
		borderBottomLeftRadius: IS_IOS ? 26 : 20,
		borderBottomRightRadius: IS_IOS ? 26 : 20,
	},
	content: {
		paddingBottom: 40,
	},
	loading: {
		marginTop: 32,
	},
	m3Gap: {
		marginBottom: 2,
	},
	meta: {
		fontSize: IS_IOS ? 13 : 14,
		lineHeight: 18,
	},
	row: {
		alignItems: "center",
		flexDirection: "row",
		gap: 12,
		minHeight: 60,
		paddingHorizontal: 16,
		paddingVertical: 10,
	},
	rowBody: {
		flex: 1,
		gap: 2,
		minWidth: 0,
	},
	segmented: {
		marginHorizontal: 16,
		marginTop: 8,
	},
	separator: {
		height: StyleSheet.hairlineWidth,
		marginLeft: 68,
	},
	status: {
		fontSize: 15,
		lineHeight: 20,
	},
	title: {
		fontSize: IS_IOS ? 17 : 16,
		lineHeight: 22,
	},
})
