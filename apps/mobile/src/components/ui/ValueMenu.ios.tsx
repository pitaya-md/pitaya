import { Host } from "@expo/ui"
import { Button, Divider, HStack, Image, Menu, Text } from "@expo/ui/swift-ui"
import {
	accessibilityLabel as accessibilityLabelModifier,
	buttonStyle,
	font,
	foregroundStyle,
	frame,
	lineLimit,
} from "@expo/ui/swift-ui/modifiers"
import { Fragment } from "react"

import type { ValueMenuProps } from "@/components/ui/menuTypes"
import { useMobileColors } from "@/hooks/useMobileColors"

/** The system menu of a value, with the arrows that iOS puts beside a choice. */
export function ValueMenu({ accessibilityLabel, empty, groups, title }: ValueMenuProps) {
	const { colors } = useMobileColors()
	return (
		<Host matchContents={{ vertical: true }}>
			<Menu
				label={
					<HStack modifiers={[frame({ alignment: "leading", maxWidth: Infinity, minHeight: 44 })]} spacing={5}>
						<Text
							modifiers={[
								font({ textStyle: "subheadline" }),
								foregroundStyle(empty ? colors.tertiaryLabel : colors.label),
								lineLimit(1),
							]}
						>
							{title}
						</Text>
						<Image color={colors.tertiaryLabel} size={10} systemName="chevron.up.chevron.down" />
					</HStack>
				}
				modifiers={[buttonStyle("plain"), accessibilityLabelModifier(accessibilityLabel)]}
			>
				{groups
					.filter((group) => group.length > 0)
					.map((group, index) => (
						<Fragment key={group[0].key}>
							{index > 0 ? <Divider /> : null}
							{group.map((item) => (
								<Button
									key={item.key}
									label={item.label}
									onPress={item.onPress}
									role={item.destructive ? "destructive" : "default"}
									systemImage={item.checked ? "checkmark" : item.icon?.sf}
								/>
							))}
						</Fragment>
					))}
			</Menu>
		</Host>
	)
}
