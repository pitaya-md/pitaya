import { useTasks } from "@/features/today/tasksStore"

export function useTodayBadge(): string | undefined {
	const count = useTasks().dueCount
	return count > 0 ? String(count) : undefined
}
