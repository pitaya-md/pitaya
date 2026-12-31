import { router } from "expo-router"

import { KeysForm } from "@/features/account/KeysForm"

export function KeysScreen() {
	return <KeysForm onDone={() => router.back()} />
}
