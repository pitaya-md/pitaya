import { type ReactNode, useEffect, useMemo, useState } from "react"

import type { StepScheme } from "@/components/ui/stepScreenTypes"
import type { FolderContents } from "@/features/onboarding/folderContents"
import { AddVaultContext, type VaultFlowBase } from "@/features/vault/addVaultContext"
import { setVaultFlowBase } from "@/features/vault/addVaultNavigation"
import {
	type AddVaultPath,
	type AddVaultState,
	createAddVaultState,
	type PickedVaultFolder,
} from "@/features/vault/addVaultState"

let pendingFolder: PickedVaultFolder | null = null

export function rememberPickedFolder(folder: PickedVaultFolder): void {
	pendingFolder = folder
}

export function VaultFlowProvider({
	base,
	children,
	isFirst,
	remoteId,
	start,
}: {
	base: VaultFlowBase
	children: ReactNode
	isFirst: boolean
	remoteId: string | null
	start: AddVaultPath | "choose"
}) {
	const [state, setState] = useState<AddVaultState>(() => {
		const next = createAddVaultState(start, remoteId)
		if (!pendingFolder) return next
		const folder = pendingFolder
		pendingFolder = null
		return { ...next, folder, name: folder.name, path: "open" }
	})
	const [contents, setContents] = useState<FolderContents | null>(null)
	const [hidden, setHidden] = useState<readonly string[]>([])
	const [scheme, setScheme] = useState<StepScheme>("system")
	const [usesObsidian, setUsesObsidian] = useState(true)

	useEffect(() => {
		setVaultFlowBase(base)
	}, [base])

	const value = useMemo(
		() => ({
			base,
			contents,
			hidden,
			isFirst,
			patch: (next: Partial<AddVaultState>) => setState((current) => ({ ...current, ...next })),
			scheme,
			setContents,
			setHidden,
			setScheme,
			setUsesObsidian,
			state,
			usesObsidian,
		}),
		[base, contents, hidden, isFirst, scheme, state, usesObsidian],
	)

	return <AddVaultContext value={value}>{children}</AddVaultContext>
}
