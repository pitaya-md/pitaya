export const RECENT_COMMAND_LIMIT = 10

export function pushRecentCommandId(
	ids: readonly string[],
	commandId: string,
	limit = RECENT_COMMAND_LIMIT,
): string[] {
	return [commandId, ...ids.filter((id) => id !== commandId)].slice(0, limit)
}

export function normalizeRecentCommandIds(value: unknown, limit = RECENT_COMMAND_LIMIT): string[] {
	if (!Array.isArray(value)) return []
	const ids: string[] = []
	for (const id of value) {
		if (typeof id !== "string" || !id || ids.includes(id)) continue
		ids.push(id)
		if (ids.length >= limit) break
	}
	return ids
}
