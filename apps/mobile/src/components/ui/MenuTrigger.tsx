import { type ComponentRef, type ReactNode, useContext, useRef, useState } from "react"
import { Pressable, type StyleProp, type View, type ViewStyle } from "react-native"

import { GlassMenu, type MenuAnchor } from "@/components/ui/GlassMenu"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { SCROLLED_PRESS, ScrolledBy } from "@/components/ui/scrolledBy"

/** A button of Android that opens a glass menu beside itself. */
export function MenuTrigger({
	accessibilityLabel,
	children,
	groups,
	header,
	style,
}: {
	accessibilityLabel: string
	children: ReactNode
	groups: MenuGroup[]
	header?: string
	style: StyleProp<ViewStyle>
}) {
	const buttonRef = useRef<ComponentRef<typeof View>>(null)
	const scrolledBy = useContext(ScrolledBy)
	const [anchor, setAnchor] = useState<MenuAnchor | null>(null)
	return (
		<>
			<Pressable
				accessibilityLabel={accessibilityLabel}
				accessibilityRole="button"
				accessibilityState={{ expanded: anchor !== null }}
				onPress={() =>
					buttonRef.current?.measureInWindow((x, y, width, height) =>
						setAnchor({ height, width, x, y: y - (scrolledBy?.current ?? 0) }),
					)
				}
				pressRetentionOffset={scrolledBy ? SCROLLED_PRESS : undefined}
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
					onClose={() => setAnchor(null)}
				/>
			) : null}
		</>
	)
}
