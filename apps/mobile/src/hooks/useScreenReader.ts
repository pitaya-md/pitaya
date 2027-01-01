import { useEffect, useState } from "react"
import { AccessibilityInfo } from "react-native"

export function useScreenReader(): boolean {
	const [isOn, setIsOn] = useState(false)
	useEffect(() => {
		const changes = AccessibilityInfo.addEventListener("screenReaderChanged", setIsOn)
		AccessibilityInfo.isScreenReaderEnabled().then(setIsOn, (error: unknown) =>
			console.warn("[accessibility] the screen reader is unknown:", error),
		)
		return () => changes.remove()
	}, [])
	return isOn
}
