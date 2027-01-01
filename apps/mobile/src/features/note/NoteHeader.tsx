import type { NativeStackNavigationOptions } from "expo-router"
import { Stack, useNavigation } from "expo-router"
import { Platform, StyleSheet, View } from "react-native"

import { HeaderActions } from "@/components/ui/HeaderActions"
import { HeaderBackButton } from "@/components/ui/HeaderBackButton"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import type { SymbolName } from "@/components/ui/Symbol"
import { toolbarMenuGroups } from "@/components/ui/toolbarMenuGroups"
import { AndroidFindBar } from "@/features/note/FindBar"
import { NOTE_MENU_ICON, NOTE_MENU_LABEL } from "@/features/note/noteMenu"
import { QuietControl } from "@/features/note/QuietControl"
import type { FindInNote } from "@/features/note/useFindInNote"
import type { MobileColors } from "@/theme/themeLook"

const IS_IOS = Platform.OS === "ios"

/** What the title leaves free above it for the buttons. */
export const TOP_BAR_HEIGHT = 52

const EDIT_LABEL = "Edit note"

const EDIT_ICON: SymbolName = { name: "pencil", sf: "pencil" }

export interface NoteHeaderState {
	colors: MobileColors
	find: FindInNote
	menuGroups: MenuGroup[]
	/** Only while the note is open for reading, so there is one tap back to writing. */
	onEdit?: () => void
	title: string
}

function AndroidActions({ state }: { state: NoteHeaderState }) {
	return (
		<HeaderActions>
			{state.onEdit ? (
				<HeaderIconButton
					accessibilityLabel={EDIT_LABEL}
					icon={EDIT_ICON}
					onPress={state.onEdit}
				/>
			) : null}
			<NativeMenu
				accessibilityLabel={NOTE_MENU_LABEL}
				groups={state.menuGroups}
				icon={NOTE_MENU_ICON}
			/>
		</HeaderActions>
	)
}

/** The buttons of Android float over the note, which scrolls behind them. */
export function NoteTopBar({ isShown, state }: { isShown: boolean; state: NoteHeaderState }) {
	const navigation = useNavigation()
	if (state.find.open) {
		return (
			<View style={[styles.bar, { backgroundColor: state.colors.background }]}>
				<AndroidFindBar find={state.find} />
			</View>
		)
	}
	return (
		<QuietControl edge="top" isShown={isShown} style={styles.bar}>
			{navigation.canGoBack() ? <HeaderBackButton /> : <View />}
			<AndroidActions state={state} />
		</QuietControl>
	)
}

export function buildNoteScreenOptions(
	{ title }: NoteHeaderState,
	isShown: boolean,
): NativeStackNavigationOptions {
	if (!IS_IOS) return { headerShown: false, title }
	return {
		headerBackButtonDisplayMode: "minimal",
		headerLargeTitleEnabled: false,
		headerShadowVisible: false,
		headerShown: isShown,
		headerTitle: "",
		headerTransparent: true,
		title,
	}
}

export function NoteToolbarIos({ state }: { state: NoteHeaderState }) {
	if (state.find.open) {
		return (
			<Stack.Toolbar placement="right">
				<Stack.Toolbar.Button onPress={state.find.close} variant="done">
					Done
				</Stack.Toolbar.Button>
			</Stack.Toolbar>
		)
	}
	return (
		<Stack.Toolbar placement="right">
			{state.onEdit ? (
				<Stack.Toolbar.Button
					accessibilityLabel={EDIT_LABEL}
					icon={EDIT_ICON.sf}
					onPress={state.onEdit}
				/>
			) : null}
			<Stack.Toolbar.Menu
				accessibilityLabel={NOTE_MENU_LABEL}
				icon={NOTE_MENU_ICON.sf}
				title={NOTE_MENU_LABEL}
			>
				{toolbarMenuGroups(state.menuGroups)}
			</Stack.Toolbar.Menu>
		</Stack.Toolbar>
	)
}

const styles = StyleSheet.create({
	bar: {
		alignItems: "center",
		flexDirection: "row",
		height: TOP_BAR_HEIGHT,
		justifyContent: "space-between",
		left: 0,
		paddingHorizontal: 8,
		position: "absolute",
		right: 0,
		top: 0,
	},
})
