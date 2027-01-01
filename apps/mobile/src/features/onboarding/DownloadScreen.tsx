import { useEffect, useRef } from "react"

import { StepNote, StepScreen, StepSpinner } from "@/components/ui/StepScreen"
import { openPreparedVault } from "@/features/onboarding/openPreparedVault"
import { holdStart } from "@/features/onboarding/startHold"
import { useAddVault } from "@/features/vault/addVaultContext"
import { useDownloadProgress } from "@/features/vault/vaultSyncAdapter"
import { showVaultError } from "@/features/vault/vaultErrors"

export function DownloadScreen() {
	const flow = useAddVault()
	const started = useRef(false)
	const progress = useDownloadProgress(true)
	const entry = flow.state.entry
	const name = entry?.name ?? flow.state.remote?.name ?? "vault"

	useEffect(() => {
		if (!entry || started.current) return
		started.current = true
		void openPreparedVault(entry, {
			hold: true,
			scheme: flow.isFirst ? flow.scheme : null,
			usesObsidianSettings: false,
		}).catch((error: unknown) => {
			holdStart(false)
			showVaultError("Couldn't open the vault", error)
		})
	}, [entry, flow.isFirst, flow.scheme, started])

	const percent = Math.round(progress * 100)
	return (
		<StepScreen
			message="The notes come from your account. You can open the vault when they are here."
			primary={{
				disabled: progress < 1,
				label: `Open ${name}`,
				onPress: () => holdStart(false),
			}}
			symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
			title="Downloading"
		>
			{progress < 1 ? <StepSpinner label={`${percent}%`} /> : <StepNote>The vault is here.</StepNote>}
		</StepScreen>
	)
}
