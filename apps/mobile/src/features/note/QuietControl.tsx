import { type ReactNode, useEffect, useState } from "react"
import { Animated, type StyleProp, type ViewStyle } from "react-native"

const DISTANCE = 16
const DURATION_MS = 180

/** Controls that leave towards an edge of the screen and come back from it. */
export function QuietControl({
	children,
	edge,
	isShown,
	style,
}: {
	children: ReactNode
	edge: "top" | "bottom"
	isShown: boolean
	style?: StyleProp<ViewStyle>
}) {
	const [shown] = useState(() => new Animated.Value(isShown ? 1 : 0))
	useEffect(() => {
		const change = Animated.timing(shown, {
			duration: DURATION_MS,
			toValue: isShown ? 1 : 0,
			useNativeDriver: true,
		})
		change.start()
		return () => change.stop()
	}, [isShown, shown])
	const away = edge === "top" ? -DISTANCE : DISTANCE
	const translateY = shown.interpolate({ inputRange: [0, 1], outputRange: [away, 0] })
	return (
		<Animated.View
			pointerEvents={isShown ? "box-none" : "none"}
			style={[style, { opacity: shown, transform: [{ translateY }] }]}
		>
			{children}
		</Animated.View>
	)
}
