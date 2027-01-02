import { Text } from "react-native"

import type { HomePluginItem } from "@/features/home/useHomeSections"
import { openPluginViewRoute } from "@/features/navigation/routes"
import { PluginContributionIcon } from "@/features/plugins/PluginIcon"
import { ListCell, listCellStyles } from "@/features/search/ListCell"
import { useMobileColors } from "@/hooks/useMobileColors"

export function PluginViewRow({
	first,
	item,
	last,
}: {
	first: boolean
	item: HomePluginItem["view"]
	last: boolean
}) {
	const { colors } = useMobileColors()
	return (
		<ListCell first={first} last={last} onPress={() => openPluginViewRoute(item.viewKey)}>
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
