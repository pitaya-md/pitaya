import { useIsFocused } from "expo-router/react-navigation"
import { useEffect, useState } from "react"

import { loadVersionHistory, type VersionHistory } from "@/features/history/versionHistoryAdapter"

export function useVersionHistory(filePath: string | null): {
	history: VersionHistory | null
} {
	const [history, setHistory] = useState<VersionHistory | null>(null)
	const focused = useIsFocused()

	useEffect(() => {
		if (!focused) return
		let cancelled = false
		void loadVersionHistory(filePath).then((loaded) => {
			if (!cancelled) setHistory(loaded)
		})
		return () => {
			cancelled = true
		}
	}, [filePath, focused])

	return { history }
}

export function readParam(value: string | string[] | undefined): string | null {
	const resolved = Array.isArray(value) ? value[0] : value
	return resolved ? resolved : null
}
