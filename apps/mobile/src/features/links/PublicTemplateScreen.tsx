import { router, Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"
import { StyleSheet, View } from "react-native"

import { EmptyState } from "@/components/ui/EmptyState"
import { readParam } from "@/features/history/useVersionHistory"
import { fetchPublicTemplate } from "@/features/templates/publicTemplates"
import { useMobileColors } from "@/hooks/useMobileColors"
import { getErrorMessage } from "@/utils/reportAppError"

export function PublicTemplateScreen() {
	const { colors } = useMobileColors()
	const params = useLocalSearchParams<{ slug?: string | string[] }>()
	const slug = readParam(params.slug)
	const [error, setError] = useState<string | null>(null)

	useEffect(() => {
		if (!slug) return
		let canceled = false
		void fetchPublicTemplate(slug).then(
			() => {
				if (canceled) return
				router.replace({ pathname: "/from-template", params: { templateId: slug } })
			},
			(reason: unknown) => {
				if (!canceled) setError(getErrorMessage(reason))
			},
		)
		return () => {
			canceled = true
		}
	}, [slug])

	return (
		<View style={[styles.root, { backgroundColor: colors.groupedBackground }]}>
			<Stack.Screen options={{ headerLargeTitleEnabled: false, title: "Template" }} />
			<EmptyState
				description={error ?? undefined}
				icon={{ name: "layout-template", sf: "doc.on.doc" }}
				title={
					!slug ? "This link is incomplete" : error ? "Could not open the template" : "Opening…"
				}
			/>
		</View>
	)
}

const styles = StyleSheet.create({
	root: {
		flex: 1,
	},
})
