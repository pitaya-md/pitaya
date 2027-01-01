import { type Href, router, useNavigation } from "expo-router"

import type { AddVaultRoute, VaultFlowBase } from "@/features/vault/addVaultContext"

let flowBase: VaultFlowBase = "/add-vault"

export function setVaultFlowBase(base: VaultFlowBase): void {
	flowBase = base
}

export function vaultFlowHref(route: AddVaultRoute | "" = ""): Href {
	return (route ? `${flowBase}/${route}` : flowBase) as Href
}

export function pushAddVaultStep(route: AddVaultRoute): void {
	router.push(vaultFlowHref(route))
}

export function useCloseAddVault(): () => void {
	const navigation = useNavigation("/")
	return () => {
		if (navigation.canGoBack()) navigation.goBack()
	}
}
