import { KeysForm } from "@/features/account/KeysForm"
import { finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { isNewRemote } from "@/features/vault/addVaultState"

export function AddVaultKeysScreen() {
	const flow = useAddVault()

	async function finish() {
		const finished = await finishSyncedVault(flow.state, flow.patch)
		if (finished.result === "keys") throw new Error("This vault is still locked. Try again.")
		if (finished.result !== "done") return
		if (finished.entry) flow.patch({ entry: finished.entry })
		if (isNewRemote(flow.state) || flow.state.path === "download") {
			pushAddVaultStep("download")
			return
		}
		pushAddVaultStep("protection")
	}

	return <KeysForm onDone={finish} />
}
