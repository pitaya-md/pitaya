import { Platform, Text } from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { openAllFiles } from "@/features/navigation/routes"
import { ListCell, listCellStyles } from "@/features/search/ListCell"
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_IOS = Platform.OS === "ios"

export function AllFilesRow({ first, last }: { first: boolean; last: boolean }) {
	const { colors } = useMobileColors()
	return (
		<ListCell first={first} last={last} onPress={openAllFiles}>
			<SymbolIcon color={colors.secondaryLabel} name="folder-open" size={IS_IOS ? 22 : 24} />
			<Text
				numberOfLines={1}
				style={[listCellStyles.title, listCellStyles.body, { color: colors.label }]}
			>
				All files
			</Text>
			<SymbolIcon color={colors.tertiaryLabel} name="chevron-right" size={IS_IOS ? 13 : 24} />
		</ListCell>
	)
}
