import { createContext, useContext } from "react"

import type { StepScheme } from "@/components/ui/stepScreenTypes"
import type { FolderContents } from "@/features/onboarding/folderContents"
import type { AddVaultPatch } from "@/features/vault/addVaultActions"
import type { AddVaultState } from "@/features/vault/addVaultState"

export type AddVaultRoute =
	| "name"
	| "sync"
	| "remote"
	| "keys"
	| "folder"
	| "scheme"
	| "protection"
	| "get"
	| "waiting"
	| "download"

export type VaultFlowBase = "/add-vault" | "/start"

export interface AddVaultContextValue {
	base: VaultFlowBase
	contents: FolderContents | null
	hidden: readonly string[]
	isFirst: boolean
	patch: AddVaultPatch
	scheme: StepScheme
	setContents: (contents: FolderContents | null) => void
	setHidden: (hidden: readonly string[]) => void
	setScheme: (scheme: StepScheme) => void
	setUsesObsidian: (value: boolean) => void
	state: AddVaultState
	usesObsidian: boolean
}

export const AddVaultContext = createContext<AddVaultContextValue | null>(null)

export function useAddVault(): AddVaultContextValue {
	const value = useContext(AddVaultContext)
	if (!value) throw new Error("useAddVault must be used inside the add-vault layout")
	return value
}
