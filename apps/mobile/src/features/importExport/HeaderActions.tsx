import { Stack, useNavigation } from "expo-router"
import { Platform, Pressable, StyleSheet, Text } from "react-native"

import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import type { SymbolName } from "@/components/ui/Symbol"
import { useMobileColors } from "@/hooks/useMobileColors"

export interface HeaderAction {
	disabled?: boolean
	icon?: SymbolName
	label: string
	onPress: () => void
	primary?: boolean
}

export const CLOSE_ICON: SymbolName = { name: "close", sf: "xmark" }

const NOOP = () => undefined

function AndroidAction({ action }: { action: HeaderAction }) {
	const { colors } = useMobileColors()
	if (action.icon) {
		return (
			<HeaderIconButton
				accessibilityLabel={action.label}
				icon={action.icon}
				onPress={action.disabled ? NOOP : action.onPress}
			/>
		)
	}
	return (
		<Pressable
			accessibilityRole="button"
			accessibilityState={{ disabled: action.disabled }}
			disabled={action.disabled}
			onPress={action.onPress}
			style={({ pressed }) => [
				styles.button,
				action.primary ? { backgroundColor: colors.tintFill } : null,
				{ opacity: action.disabled ? 0.4 : pressed ? 0.6 : 1 },
			]}
		>
			<Text style={[styles.label, { color: action.primary ? colors.onTint : colors.tint }]}>
				{action.label}
			</Text>
		</Pressable>
	)
}

export function HeaderActions({ left, right }: { left?: HeaderAction; right?: HeaderAction }) {
	if (Platform.OS !== "ios") {
		return (
			<Stack.Screen
				options={{
					headerLeft: left ? () => <AndroidAction action={left} /> : undefined,
					headerRight: right ? () => <AndroidAction action={right} /> : undefined,
				}}
			/>
		)
	}
	return (
		<>
			{left ? (
				<Stack.Toolbar placement="left">
					<Stack.Toolbar.Button
						accessibilityLabel={left.label}
						disabled={left.disabled}
						icon={left.icon?.sf}
						onPress={left.onPress}
					>
						{left.icon ? undefined : left.label}
					</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
			{right ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Button
						accessibilityLabel={right.label}
						disabled={right.disabled}
						icon={right.icon?.sf}
						onPress={right.onPress}
						variant={right.primary ? "prominent" : "plain"}
					>
						{right.icon ? undefined : right.label}
					</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
		</>
	)
}

export function useCloseSheetStack(): () => void {
	const navigation = useNavigation()
	return () => {
		const parent = navigation.getParent()
		if (parent?.canGoBack()) parent.goBack()
		else if (navigation.canGoBack()) navigation.goBack()
	}
}

const styles = StyleSheet.create({
	button: {
		alignItems: "center",
		borderRadius: 22,
		height: 44,
		justifyContent: "center",
		paddingHorizontal: 18,
	},
	label: {
		fontSize: 15,
		fontWeight: "600",
	},
})
