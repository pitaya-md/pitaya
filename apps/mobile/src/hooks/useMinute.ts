import { useFocusEffect } from "expo-router"
import { useCallback, useState } from "react"

const MINUTE_MS = 60_000

/** Draws the screen again each minute while it is in front, for texts such as "5 minutes ago". */
export function useMinute(): number {
	const [now, setNow] = useState(() => Date.now())
	useFocusEffect(
		useCallback(() => {
			setNow(Date.now())
			const timer = setInterval(() => setNow(Date.now()), MINUTE_MS)
			return () => clearInterval(timer)
		}, []),
	)
	return now
}
