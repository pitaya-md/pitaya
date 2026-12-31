import { Stack } from "expo-router/stack"

import { useStackScreenOptions } from "@/features/navigation/useStackScreenOptions"

export const unstable_settings = {
	notes: { anchor: "index" },
	search: { anchor: "search" },
	tags: { anchor: "tags" },
	today: { anchor: "today" },
}

const tabRoots: Record<string, { name: string; title: string }> = {
	"(search)": { name: "search", title: "Search" },
	"(tags)": { name: "tags", title: "Tags" },
	"(today)": { name: "today", title: "Today" },
}

export default function TabStackLayout({ segment }: { segment: string }) {
	const screenOptions = useStackScreenOptions()
	const root = tabRoots[segment]

	return (
		<Stack screenOptions={screenOptions}>
			<Stack.Screen
				name={root?.name ?? "index"}
				options={{ headerLargeTitleEnabled: root !== undefined, title: root?.title ?? "" }}
			/>
			<Stack.Screen name="bookmarks" options={{ title: "Bookmarks" }} />
			<Stack.Screen name="version-history" options={{ title: "Version history" }} />
		</Stack>
	)
}
