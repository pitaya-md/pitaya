import { StepNote, StepScreen } from "@/components/ui/StepScreen"
import { finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { describeServerVault } from "@/features/vault/vaultStatus"

export function GetVaultScreen() {
	const flow = useAddVault()
	const vault = flow.state.remote
	const name = vault?.name ?? "this vault"

	async function download() {
		const finished = await finishSyncedVault(flow.state, flow.patch)
		if (finished.result === "keys") {
			pushAddVaultStep("keys")
			return
		}
		if (finished.result !== "done" || !finished.entry) return
		flow.patch({ entry: finished.entry, path: "download" })
		pushAddVaultStep("download")
	}

	return (
		<StepScreen
			message={vault ? describeServerVault(vault) : "The vault comes from your account."}
			primary={{
				busy: flow.state.busy,
				disabled: !vault,
				label: flow.state.busy ? "Preparing" : "Download and Open",
				onPress: () => void download(),
			}}
			symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
			title={name}
		>
			<StepNote>
				The notes stay in a folder on this phone. There is no other place to save them.
			</StepNote>
		</StepScreen>
	)
}
