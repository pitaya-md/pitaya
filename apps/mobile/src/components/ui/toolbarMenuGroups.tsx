import { Stack } from "expo-router"

import type { MenuGroup } from "@/components/ui/menuTypes"

/** The toolbar reads its children by type, so these cannot be wrapped in a component. */
export function toolbarMenuGroups(groups: MenuGroup[]) {
	return groups.map((group) => (
		<Stack.Toolbar.Menu inline key={group[0]?.key ?? "group"}>
			{group.map((item) => (
				<Stack.Toolbar.MenuAction
					destructive={item.destructive}
					disabled={item.disabled}
					icon={item.icon?.sf}
					isOn={item.checked}
					key={item.key}
					onPress={item.onPress}
					subtitle={item.subtitle}
				>
					{item.label}
				</Stack.Toolbar.MenuAction>
			))}
		</Stack.Toolbar.Menu>
	))
}
