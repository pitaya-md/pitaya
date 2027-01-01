import { useState } from "react"

import { StepChoice, StepScreen } from "@/components/ui/StepScreen"
import { RequireAccount } from "@/features/account/RequireAccount"
import { AddVaultCancelButton } from "@/features/vault/AddVaultCancelButton"
import { AddVaultRemoteScreen } from "@/features/vault/AddVaultRemoteScreen"
import { pickVaultFolder } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep, useCloseAddVault } from "@/features/vault/addVaultNavigation"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"
import { useVaultSwitcher } from "@/features/vault/useVaultSwitcher"

export function AddVaultChooseScreen() {
	const { patch, state } = useAddVault()
	const close = useCloseAddVault()
	const { openVault } = useVaultSwitcher()
	const [startsWithDownload] = useState(state.path === "download")

	if (startsWithDownload) {
		return (
			<RequireAccount>
				<AddVaultRemoteScreen first />
			</RequireAccount>
		)
	}

	function create() {
		patch({
			entry: null,
			folder: null,
			mode: null,
			name: "My Notes",
			path: "create",
			remoteId: null,
		})
		pushAddVaultStep("name")
	}

	async function openFolder() {
		patch({ entry: null, mode: null, remoteId: null })
		const result = await pickVaultFolder(patch)
		if (result.kind === "picked") {
			pushAddVaultStep("folder")
			return
		}
		if (result.kind !== "existing") return
		close()
		await openVault(result.entry)
	}

	function download() {
		patch({ entry: null, mode: "sync", path: "download", remoteId: null })
		pushAddVaultStep("remote")
	}

	return (
		<>
			<AddVaultCancelButton />
			<StepScreen
				message="Create a vault, open a folder, or get one from your account."
				symbol={{ name: "folder-plus", sf: "folder.badge.plus" }}
				title="Add vault"
			>
				<StepChoice
					detail="Start with an empty vault"
					onPress={create}
					symbol={{ name: "folder-plus", sf: "folder.badge.plus" }}
					title="Create new vault"
				/>
				<StepChoice
					detail={`Use notes already on this ${DEVICE_LABEL}`}
					disabled={state.busy}
					onPress={() => void openFolder()}
					symbol={{ name: "folder-open", sf: "folder" }}
					title="Open folder"
				/>
				<StepChoice
					detail="Download a vault you synced before"
					onPress={download}
					symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
					title="Get a vault from your account"
				/>
			</StepScreen>
		</>
	)
}
