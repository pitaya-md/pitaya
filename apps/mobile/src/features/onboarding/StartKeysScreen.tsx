import { router } from "expo-router"

import { KeysForm } from "@/features/account/KeysForm"
import { AddVaultKeysScreen } from "@/features/vault/AddVaultKeysScreen"
import { useAddVault } from "@/features/vault/addVaultContext"

export function StartKeysScreen() {
	const flow = useAddVault()
	const inSetup = flow.state.mode === "sync" && flow.state.path !== null
	if (inSetup) return <AddVaultKeysScreen />
	return <KeysForm onDone={() => router.replace("/start/vaults")} />
}
