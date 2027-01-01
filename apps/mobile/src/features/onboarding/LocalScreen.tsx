import { router } from "expo-router"

import { StepChoice, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { pickVaultFolder } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { openRegisteredVault } from "@/features/vault/vaultAccess"
import { triggerSelectionHaptic } from "@/utils/haptics"

export function LocalScreen() {
	const flow = useAddVault()

	async function openFolder() {
		triggerSelectionHaptic()
		flow.patch({ entry: null, mode: "keep", path: "open", remoteId: null })
		const result = await pickVaultFolder(flow.patch)
		if (result.kind === "picked") pushAddVaultStep("folder")
		if (result.kind === "existing") await openRegisteredVault(result.entry)
	}

	return (
		<StepScreen
			links={[
				{
					label: "Changed your mind? Sign in to my account",
					onPress: () => router.push("/start/browser"),
				},
			]}
			message="Everything stays here and works without the internet."
			symbol={{ name: "laptop", sf: "iphone" }}
			title="Start on this phone"
		>
			<StepChoice
				detail="Start from nothing, with the name that you want"
				onPress={() => {
					triggerSelectionHaptic()
					flow.patch({
						entry: null,
						folder: null,
						mode: "keep",
						name: "My Notes",
						path: "create",
						remoteId: null,
					})
					pushAddVaultStep("name")
				}}
				symbol={{ name: "plus", sf: "plus" }}
				title="Create a new vault"
			/>
			<StepChoice
				detail="For notes and documents that you already have"
				onPress={() => void openFolder()}
				symbol={{ name: "folder-open", sf: "folder" }}
				title="Open a folder"
			/>
			<StepNote>It stays only on this phone. You can turn on sync later.</StepNote>
		</StepScreen>
	)
}
