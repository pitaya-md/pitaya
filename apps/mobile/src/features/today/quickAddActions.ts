import { addTaskFromQuickAdd } from "@pitaya/core"
import type { QuickAddResult, TaskReminder } from "@pitaya/tasks"
import { type Href, router } from "expo-router"

export function openQuickAdd(): void {
	router.push("/quick-add" as Href)
}

export async function submitQuickAdd(
	parsed: QuickAddResult,
	reminder?: TaskReminder | null,
): Promise<boolean> {
	if (!parsed.title) return false
	return addTaskFromQuickAdd(parsed, reminder)
}
