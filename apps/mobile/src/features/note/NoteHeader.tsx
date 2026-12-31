import type { NativeStackNavigationOptions } from "expo-router"
import { Stack } from "expo-router"

import { HeaderActions } from "@/components/ui/HeaderActions"
import { androidHeaderLeft } from "@/components/ui/HeaderBackButton"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import type { MenuGroup } from "@/components/ui/menuTypes"
import { NativeMenu } from "@/components/ui/NativeMenu"
import type { SymbolName } from "@/components/ui/Symbol"
import { toolbarMenuGroups } from "@/components/ui/toolbarMenuGroups"
import {
	AndroidFindHeaderLeft,
	AndroidFindHeaderRight,
	AndroidFindHeaderTitle,
} from "@/features/note/FindBar"
import { NOTE_MENU_ICON, NOTE_MENU_LABEL } from "@/features/note/noteMenu"
import type { FindInNote } from "@/features/note/useFindInNote"
import type { MobileColors } from "@/theme/themeLook"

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

export function buildNoteScreenOptions(
	state: NoteHeaderState,
	isIos: boolean,
): NativeStackNavigationOptions {
	const androidFind = !isIos && state.find.open
	return {
		headerBackButtonDisplayMode: "minimal",
		headerLargeTitleEnabled: false,
		headerShadowVisible: false,
		headerStyle: { backgroundColor: state.colors.background },
		headerTransparent: false,
		title: state.title,
		headerTitle: androidFind ? () => <AndroidFindHeaderTitle find={state.find} /> : "",
		headerLeft: isIos
			? undefined
			: androidFind
				? () => <AndroidFindHeaderLeft find={state.find} />
				: androidHeaderLeft,
		headerRight: isIos
			? undefined
			: androidFind
				? () => <AndroidFindHeaderRight find={state.find} />
				: () => <AndroidActions state={state} />,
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
