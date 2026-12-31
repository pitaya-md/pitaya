import { KeysForm } from "@/features/account/KeysForm"
import { finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"

export function AddVaultKeysScreen() {
	const { patch, state } = useAddVault()

	async function finish() {
		if ((await finishSyncedVault(state, patch)) === "done") pushAddVaultStep("done")
	}

	return <KeysForm onDone={() => void finish()} />
}
