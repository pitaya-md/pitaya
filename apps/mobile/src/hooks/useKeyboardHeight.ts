import { useEffect, useState } from "react"
import { Keyboard } from "react-native"

/** How far the keyboard reaches above the bar of the system. On Android no screen shrinks for it. */
export function useKeyboardHeight(): number {
	const [height, setHeight] = useState(0)
	useEffect(() => {
		const show = Keyboard.addListener("keyboardDidShow", (event) =>
			setHeight(event.endCoordinates.height),
		)
		const hide = Keyboard.addListener("keyboardDidHide", () => setHeight(0))
		return () => {
			show.remove()
			hide.remove()
		}
	}, [])
	return height
}
