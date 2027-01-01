const DAY_MS = 86_400_000

/** As `Today`, `Yesterday` or `Earlier`. */
export function dayLabel(timestamp: number | null, now = Date.now()): string {
	if (timestamp === null) return "Earlier"
	const today = new Date(now)
	today.setHours(0, 0, 0, 0)
	if (timestamp >= today.getTime()) return "Today"
	if (timestamp >= today.getTime() - DAY_MS) return "Yesterday"
	return "Earlier"
}
