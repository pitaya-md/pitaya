import { getErrorMessage } from "@pitaya/core"
import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"
import { ActivityIndicator, ScrollView, StyleSheet, Text } from "react-native"

import MarkdownBlock from "@/components/ui/MarkdownBlock"
import { openExternalUrl } from "@/features/marketplace/marketplaceNavigation"
import { findMarketplaceItem } from "@/features/marketplace/marketplaceStore"
import { useThemeSheet } from "@/features/themes/themeSheet"
import { useMobileColors } from "@/hooks/useMobileColors"
import { askCore } from "@/platform/core"

interface Readme {
	name: string
	/** `null` when it has none. */
	content: string | null
	problem: string | null
}

async function readReadme(kind: "plugin" | "theme", id: string): Promise<Readme> {
	const item = await findMarketplaceItem(kind, id)
	const name = item?.name ?? "README"
	try {
		const content = await askCore((core) => core.marketplaceReadme(kind, id))
		return { name, content, problem: null }
	} catch (error) {
		return { name, content: null, problem: getErrorMessage(error) }
	}
}

export function MarketplaceReadmeScreen() {
	const params = useLocalSearchParams<{ id?: string; kind?: string }>()
	const id = params.id ?? ""
	const kind = params.kind === "theme" ? "theme" : "plugin"
	const { colors } = useMobileColors()
	const themeSheet = useThemeSheet()
	const [readme, setReadme] = useState<Readme>()

	useEffect(() => {
		let isCurrent = true
		void readReadme(kind, id).then((read) => {
			if (isCurrent) setReadme(read)
		})
		return () => {
			isCurrent = false
		}
	}, [id, kind])

	return (
		<ScrollView
			contentInsetAdjustmentBehavior="automatic"
			contentContainerStyle={styles.content}
			style={{ backgroundColor: colors.background }}
		>
			<Stack.Screen options={{ title: readme?.name ?? "README" }} />
			{!readme ? (
				<ActivityIndicator color={colors.tint} />
			) : readme.content ? (
				<MarkdownBlock
					content={readme.content}
					dom={{
						matchContents: true,
						scrollEnabled: false,
						style: styles.transparent,
						useExpoDOMWebView: false,
					}}
					onLinkPress={openExternalUrl}
					themeSheet={themeSheet}
				/>
			) : (
				<Text style={[styles.message, { color: colors.secondaryLabel }]}>
					{readme.problem ?? "It has no README."}
				</Text>
			)}
		</ScrollView>
	)
}

const styles = StyleSheet.create({
	content: {
		padding: 16,
	},
	message: {
		fontSize: 15,
		textAlign: "center",
	},
	transparent: {
		backgroundColor: "transparent",
	},
})
