import { type ComponentRef, type ReactNode, useRef, useState } from "react"
import { Pressable, type StyleProp, type View, type ViewStyle } from "react-native"

import { GlassMenu, type MenuAnchor } from "@/components/ui/GlassMenu"
import type { MenuGroup } from "@/components/ui/menuTypes"

/** A button of Android that opens a glass menu beside itself. */
export function MenuTrigger({
	accessibilityLabel,
	children,
	groups,
	header,
	onOpenChange,
	style,
}: {
	accessibilityLabel: string
	children: ReactNode
	groups: MenuGroup[]
	header?: string
	onOpenChange?: (isOpen: boolean) => void
	style: StyleProp<ViewStyle>
}) {
	const buttonRef = useRef<ComponentRef<typeof View>>(null)
	const [anchor, setAnchor] = useState<MenuAnchor | null>(null)
	const open = (next: MenuAnchor | null) => {
		setAnchor(next)
		onOpenChange?.(next !== null)
	}
	return (
		<>
			<Pressable
				accessibilityLabel={accessibilityLabel}
				accessibilityRole="button"
				accessibilityState={{ expanded: anchor !== null }}
				onPress={() =>
					buttonRef.current?.measureInWindow((x, y, width, height) =>
						open({ height, width, x, y }),
					)
				}
				ref={buttonRef}
				style={({ pressed }) => [style, { opacity: pressed ? 0.5 : 1 }]}
			>
				{children}
			</Pressable>
			{anchor ? (
				<GlassMenu
					anchor={anchor}
					groups={groups}
					header={header}
					onClose={() => open(null)}
				/>
			) : null}
		</>
	)
}
