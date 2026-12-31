import { useEffect, useState } from "react"
import { Keyboard, Platform } from "react-native"

const IS_IOS = Platform.OS === "ios"

export function useKeyboardVisible(): boolean {
	const [visible, setVisible] = useState(false)
	useEffect(() => {
		const show = Keyboard.addListener(IS_IOS ? "keyboardWillShow" : "keyboardDidShow", () =>
			setVisible(true),
		)
		const hide = Keyboard.addListener(IS_IOS ? "keyboardWillHide" : "keyboardDidHide", () =>
			setVisible(false),
		)
		return () => {
			show.remove()
			hide.remove()
		}
	}, [])
	return visible
}
