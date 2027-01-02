import { router, Stack } from "expo-router"
import { useEffect, useState } from "react"
import { Alert } from "react-native"

import { StepChoice, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { saveShared, type SharedPlace, writablePlaces } from "@/features/capture/saveShared"
import { bringsNotes, sharedText, sharedTitle } from "@/features/capture/sharedContent"
import {
	forgetSharedItem,
	getSharedItems,
	nextSharedItem,
	type SharedItem,
	showSharedItems,
	useSharedItems,
} from "@/features/capture/sharedItems"
import { toast } from "@/features/feedback/useToast"
import { useVaultDisplayName } from "@/features/file-explorer/vaultDisplayName"
import { dismissSheet, openNote, presentSheet } from "@/features/navigation/routes"
import { useAccessStore } from "@/stores/accessStore"
import { useVaultStore } from "@/stores/vaultStore"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getErrorMessage } from "@/utils/reportAppError"

import { PitayaNative } from "../../../modules/pitaya-native"

const SHOWN_TEXT = 240
const SHOWN_FILES = 3

function describe(item: SharedItem): string {
	const text = sharedText(item) && (item.title || item.text.trim())
	const shown = text.length > SHOWN_TEXT ? `${text.slice(0, SHOWN_TEXT).trimEnd()}…` : text
	const names = item.files.slice(0, SHOWN_FILES).map((file) => file.name)
	const more = item.files.length - names.length
	if (more > 0) names.push(`and ${more} more`)
	return [shown, names.join("\n")].filter(Boolean).join("\n\n")
}

function usePlaces(): SharedPlace[] | null {
	const vaultPath = useVaultStore((state) => state.vault?.path)
	const evaluator = useAccessStore((state) => state.evaluator)
	const [places, setPlaces] = useState<SharedPlace[] | null>(null)
	useEffect(() => {
		if (!vaultPath) return
		let canceled = false
		void writablePlaces().then(
			(found) => {
				if (!canceled) setPlaces(found)
			},
			(error: unknown) => toast(getErrorMessage(error)),
		)
		return () => {
			canceled = true
		}
	}, [evaluator, vaultPath])
	return places
}

/** Goes back to where the person came from: the other app, or the screen below. */
async function leave(cameFromOtherApp: boolean, message: string): Promise<void> {
	if (!cameFromOtherApp && getSharedItems().items.length > 0) {
		toast(message)
		return
	}
	dismissSheet()
	if (cameFromOtherApp && PitayaNative?.leaveToOtherApp) {
		await PitayaNative.leaveToOtherApp(message)
	} else {
		toast(message)
	}
}

export function SaveSharedSheet() {
	const item = useSharedItems(nextSharedItem)
	const cameFromOtherApp = useSharedItems(({ arrivedId }) => arrivedId === item?.id)
	const vaultName = useVaultDisplayName()
	const hasOtherVaults = useVaultStore((state) => state.recentVaults.length > 1)
	const places = usePlaces()
	const [busy, setBusy] = useState(false)

	useEffect(showSharedItems, [])

	if (!item) return null

	const save = async (place: SharedPlace, opens = false) => {
		if (busy) return
		triggerSelectionHaptic()
		setBusy(true)
		try {
			const notePath = await saveShared(item, place)
			if (opens) {
				router.back()
				openNote(notePath)
			} else {
				await leave(cameFromOtherApp, `Saved to ${vaultName}`)
			}
		} catch (error) {
			Alert.alert("Couldn't save this", `${getErrorMessage(error)}\n\nIt is still here.`)
		} finally {
			setBusy(false)
		}
	}

	const discard = () => {
		const confirmed = () =>
			void forgetSharedItem(item.id).then(
				() => leave(cameFromOtherApp, "Discarded"),
				(error: unknown) => toast(getErrorMessage(error)),
			)
		Alert.alert("Discard what you shared?", "It is not in any note yet.", [
			{ style: "cancel", text: "Cancel" },
			{ onPress: confirmed, style: "destructive", text: "Discard" },
		])
	}

	const allows = (place: SharedPlace) => !busy && places?.includes(place) === true

	return (
		<>
			<Stack.Screen options={{ headerShown: false }} />
			<StepScreen
				inSheet
				links={[
					{ disabled: busy, label: "Decide later", onPress: dismissSheet },
					{ disabled: busy, label: "Discard", onPress: discard },
				]}
				message={describe(item)}
				title="Save to Pitaya"
			>
				<StepChoice
					detail={bringsNotes(item) ? "Keeps the name of the file" : sharedTitle(item)}
					disabled={!allows("new-note")}
					onPress={() => void save("new-note")}
					symbol={{ name: "file-plus", sf: "doc.badge.plus" }}
					title="New note"
				/>
				<StepChoice
					detail="Goes to the end of it"
					disabled={!allows("daily-note")}
					onPress={() => void save("daily-note")}
					symbol={{ name: "calendar", sf: "calendar" }}
					title="Today's note"
				/>
				<StepChoice
					disabled={!allows("new-note")}
					onPress={() => void save("new-note", true)}
					symbol={{ name: "pencil-line", sf: "square.and.pencil" }}
					title="New note, and open it"
				/>
				{places?.length === 0 ? (
					<StepNote>
						You only have view access in this vault. Choose another one, or decide later.
					</StepNote>
				) : null}
				{hasOtherVaults ? (
					<StepChoice
						detail={vaultName}
						disabled={busy}
						onPress={() => presentSheet("vault-switcher")}
						symbol={{ name: "folder", sf: "folder" }}
						title="Vault"
					/>
				) : null}
			</StepScreen>
		</>
	)
}
