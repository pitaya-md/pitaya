import type { SFSymbol } from "expo-symbols"
import type { ColorValue, StyleProp, ViewStyle } from "react-native"
import Svg, { Path } from "react-native-svg"

import { ICONS } from "@/components/ui/icons.generated"
import { useMobileColors } from "@/hooks/useMobileColors"

export type IconName = keyof typeof ICONS

interface IconDrawing {
	d: string
	frame: string
	stroke?: number
	filled?: boolean
}

export interface SymbolName {
	name: IconName
	sf: SFSymbol
}

export function SymbolIcon({
	color,
	name,
	size = 22,
	style,
}: {
	color?: ColorValue
	name: IconName
	size?: number
	style?: StyleProp<ViewStyle>
}) {
	const { colors } = useMobileColors()
	const drawing: IconDrawing = ICONS[name]
	const paint = color ?? colors.tint
	return (
		<Svg fill="none" height={size} style={style} viewBox={drawing.frame} width={size}>
			<Path
				d={drawing.d}
				fill={drawing.filled ? paint : "none"}
				stroke={drawing.stroke ? paint : "none"}
				strokeLinecap="round"
				strokeLinejoin="round"
				strokeWidth={drawing.stroke}
			/>
		</Svg>
	)
}
