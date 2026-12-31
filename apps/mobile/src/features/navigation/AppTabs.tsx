import { NativeTabs } from "expo-router/native-tabs"

import { useTabBarHidden } from "@/features/navigation/tabBarVisibility"
import { useTodayBadge } from "@/features/navigation/useTodayBadge"
import { useMobileColors } from "@/hooks/useMobileColors"

export function AppTabs() {
	const hidden = useTabBarHidden()
	const badge = useTodayBadge()
	const { colors } = useMobileColors()

	return (
		<NativeTabs
			badgeBackgroundColor={colors.destructive}
			badgeTextColor={colors.onDestructive}
			hidden={hidden}
			iconColor={{ default: colors.label, selected: colors.tint }}
			labelStyle={{ default: { color: colors.label }, selected: { color: colors.tint } }}
			minimizeBehavior="onScrollDown"
			tintColor={colors.tint}
		>
			<NativeTabs.Trigger name="(notes)">
				<NativeTabs.Trigger.Icon sf="note.text" />
				<NativeTabs.Trigger.Label>Notes</NativeTabs.Trigger.Label>
			</NativeTabs.Trigger>
			<NativeTabs.Trigger name="(today)">
				<NativeTabs.Trigger.Icon
					sf={{ default: "checkmark.circle", selected: "checkmark.circle.fill" }}
				/>
				<NativeTabs.Trigger.Label>Today</NativeTabs.Trigger.Label>
				{badge ? <NativeTabs.Trigger.Badge>{badge}</NativeTabs.Trigger.Badge> : null}
			</NativeTabs.Trigger>
			<NativeTabs.Trigger name="(tags)">
				<NativeTabs.Trigger.Icon sf="number" />
				<NativeTabs.Trigger.Label>Tags</NativeTabs.Trigger.Label>
			</NativeTabs.Trigger>
			<NativeTabs.Trigger name="(search)" role="search">
				<NativeTabs.Trigger.Icon sf="magnifyingglass" />
				<NativeTabs.Trigger.Label>Search</NativeTabs.Trigger.Label>
			</NativeTabs.Trigger>
		</NativeTabs>
	)
}
