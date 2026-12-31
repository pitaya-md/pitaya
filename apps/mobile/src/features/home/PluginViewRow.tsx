import type { ContributionIcon } from "@pitaya/plugin-host-core"
import { Text } from "react-native"

import { openPluginView } from "@/features/plugins/openPluginView"
import { PluginContributionIcon } from "@/features/plugins/PluginIcon"
import { ListCell, listCellStyles } from "@/features/search/ListCell"
import { useMobileColors } from "@/hooks/useMobileColors"

export function PluginViewRow({
	first,
	item,
	last,
}: {
	first: boolean
	item: { icon?: ContributionIcon; label: string; viewKey: string }
	last: boolean
}) {
	const { colors } = useMobileColors()
	return (
		<ListCell first={first} last={last} onPress={() => openPluginView(item.viewKey)}>
			<PluginContributionIcon color={colors.secondaryLabel} name={item.icon} size={22} />
			<Text
				numberOfLines={1}
				style={[listCellStyles.title, listCellStyles.body, { color: colors.label }]}
			>
				{item.label}
			</Text>
		</ListCell>
	)
}
