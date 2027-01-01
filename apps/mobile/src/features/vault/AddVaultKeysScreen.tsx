import { KeysForm } from "@/features/account/KeysForm"
import { finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"

export function AddVaultKeysScreen() {
	const flow = useAddVault()

	async function finish() {
		const finished = await finishSyncedVault(flow.state, flow.patch)
		if (finished.result !== "done") return
		if (finished.entry) flow.patch({ entry: finished.entry })
		if (flow.isFirst) pushAddVaultStep("scheme")
		else pushAddVaultStep("done")
	}

	return <KeysForm onDone={() => void finish()} />
}
