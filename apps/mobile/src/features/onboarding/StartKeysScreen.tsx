import { router } from "expo-router"

import { KeysForm } from "@/features/account/KeysForm"

export function StartKeysScreen() {
	return <KeysForm onDone={() => router.replace("/start/vaults")} />
}
