import { type BottomTabBarProps, Tabs } from "expo-router/js-tabs"
import { Pressable, StyleSheet, Text, View } from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { type IconName, SymbolIcon } from "@/components/ui/Symbol"
import { TAB_BAR_HEIGHT, TAB_BAR_MARGIN } from "@/features/navigation/tabBarSpace"
import { useTabBarHidden } from "@/features/navigation/tabBarVisibility"
import { useTodayBadge } from "@/features/navigation/useTodayBadge"
import { useKeyboardVisible } from "@/hooks/useKeyboardVisible"
import { useMobileColors } from "@/hooks/useMobileColors"
import { GLASS } from "@/theme/glass"

const TAB_ITEMS: readonly { icon: IconName; label: string; route: string }[] = [
	{ icon: "note", label: "Notes", route: "(notes)" },
	{ icon: "circle-check", label: "Today", route: "(today)" },
	{ icon: "hash", label: "Tags", route: "(tags)" },
]
const SEARCH_ROUTE = "(search)"

function TabBar({ emitter, navigateToTab, state }: BottomTabBarProps) {
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const hidden = useTabBarHidden()
	const keyboardVisible = useKeyboardVisible()
	const badge = useTodayBadge()
	const focusedRoute = state.routes[state.index].name
	const glass = GLASS[colors.scheme].control

	function select(name: string): void {
		const route = state.routes.find((candidate) => candidate.name === name)
		if (!route) return
		const event = emitter.emit({ canPreventDefault: true, target: route.key, type: "tabPress" })
		if (name !== focusedRoute && !event.defaultPrevented) navigateToTab(route.key)
	}

	if (hidden || keyboardVisible) return null
	return (
		<View
			pointerEvents="box-none"
			style={[
				styles.bar,
				{
					experimental_backgroundImage: `linear-gradient(transparent, ${colors.groupedBackground} 70%)`,
					paddingBottom: Math.max(insets.bottom, TAB_BAR_MARGIN),
				},
			]}
		>
			<View accessibilityRole="tablist" style={[styles.tabs, glass]}>
				{TAB_ITEMS.map((item) => {
					const selected = item.route === focusedRoute
					const color = selected ? colors.tint : colors.label
					const count = item.route === "(today)" ? badge : undefined
					return (
						<Pressable
							accessibilityLabel={count ? `${item.label}, ${count} tasks` : item.label}
							accessibilityRole="tab"
							accessibilityState={{ selected }}
							key={item.route}
							onPress={() => select(item.route)}
							style={[styles.tab, selected ? { backgroundColor: colors.hover } : null]}
						>
							<SymbolIcon color={color} name={item.icon} size={23} />
							<Text style={[styles.label, { color }]}>{item.label}</Text>
							{count ? (
								<Text
									style={[
										styles.badge,
										{ backgroundColor: colors.destructive, color: colors.onDestructive },
									]}
								>
									{count}
								</Text>
							) : null}
						</Pressable>
					)
				})}
			</View>
			<Pressable
				accessibilityLabel="Search"
				accessibilityRole="tab"
				accessibilityState={{ selected: focusedRoute === SEARCH_ROUTE }}
				onPress={() => select(SEARCH_ROUTE)}
				style={[styles.search, glass]}
			>
				<SymbolIcon
					color={focusedRoute === SEARCH_ROUTE ? colors.tint : colors.label}
					name="search"
					size={24}
				/>
			</Pressable>
		</View>
	)
}

export function AppTabs() {
	return (
		<Tabs
			screenOptions={{ headerShown: false }}
			tabBar={(props) => <TabBar {...props} />}
		>
			<Tabs.Screen name="(notes)" />
			<Tabs.Screen name="(today)" />
			<Tabs.Screen name="(tags)" />
			<Tabs.Screen name={SEARCH_ROUTE} />
		</Tabs>
	)
}

const styles = StyleSheet.create({
	badge: {
		borderRadius: 8,
		fontSize: 11,
		fontWeight: "600",
		lineHeight: 16,
		minWidth: 16,
		overflow: "hidden",
		paddingHorizontal: 4,
		position: "absolute",
		right: 16,
		textAlign: "center",
		top: 4,
	},
	bar: {
		bottom: 0,
		flexDirection: "row",
		justifyContent: "space-between",
		left: 0,
		paddingHorizontal: 18,
		paddingTop: 24,
		position: "absolute",
		right: 0,
	},
	label: {
		fontSize: 11.5,
		fontWeight: "500",
		lineHeight: 15,
	},
	search: {
		alignItems: "center",
		borderRadius: 29,
		height: 58,
		justifyContent: "center",
		width: 58,
	},
	tab: {
		alignItems: "center",
		borderRadius: 27,
		gap: 2,
		justifyContent: "center",
		width: 82,
	},
	tabs: {
		borderRadius: TAB_BAR_HEIGHT / 2,
		flexDirection: "row",
		height: TAB_BAR_HEIGHT,
		padding: 4,
	},
})
