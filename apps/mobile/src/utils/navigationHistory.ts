export interface NavigationHistory {
	entries: string[]
	index: number
}

export type NavigationDirection = -1 | 1

const NAVIGATION_HISTORY_LIMIT = 50

export const EMPTY_NAVIGATION_HISTORY: NavigationHistory = { entries: [], index: -1 }

export function pushNavigationPath(
	history: NavigationHistory,
	filePath: string,
): NavigationHistory {
	if (history.entries[history.index] === filePath) return history
	const entries = [...history.entries.slice(0, history.index + 1), filePath].slice(
		-NAVIGATION_HISTORY_LIMIT,
	)
	return { entries, index: entries.length - 1 }
}

export function stepNavigationHistory(
	history: NavigationHistory,
	direction: NavigationDirection,
): { history: NavigationHistory; filePath: string } | null {
	const index = history.index + direction
	const filePath = history.entries[index]
	return filePath === undefined ? null : { history: { entries: history.entries, index }, filePath }
}

export function renameNavigationPaths(
	history: NavigationHistory,
	rename: (filePath: string) => string | null,
): NavigationHistory {
	return { entries: history.entries.map((path) => rename(path) ?? path), index: history.index }
}
