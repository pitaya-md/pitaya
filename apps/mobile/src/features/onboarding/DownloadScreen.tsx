import { useEffect, useRef } from "react"

import { StepNote, StepScreen, StepSpinner } from "@/components/ui/StepScreen"
import { openPreparedVault } from "@/features/onboarding/openPreparedVault"
import { holdStart } from "@/features/onboarding/startHold"
import { useAddVault } from "@/features/vault/addVaultContext"
import { useDownloadProgress } from "@/features/vault/vaultSyncAdapter"
import { showVaultError } from "@/features/vault/vaultErrors"
import { router } from "expo-router"

export function DownloadScreen() {
	const flow = useAddVault()
	const started = useRef(false)
	const progress = useDownloadProgress(true)
	const entry = flow.state.entry
	const name = entry?.name ?? flow.state.remote?.name ?? "vault"
	const isHere = progress >= 1

	useEffect(() => {
		if (!entry || started.current) return
		started.current = true
		void openPreparedVault(entry, {
			hold: flow.base === "/start",
			scheme: flow.isFirst ? flow.scheme : null,
			usesObsidianSettings: false,
		}).catch((error: unknown) => {
			holdStart(false)
			showVaultError("Couldn't open the vault", error)
		})
	}, [entry, flow.base, flow.isFirst, flow.scheme, started])

	function openNow() {
		if (flow.base === "/start") holdStart(false)
		else if (router.canGoBack()) router.back()
	}

	const percent = Math.round(progress * 100)
	return (
		<StepScreen
			message={
				isHere
					? "All of it is on this phone, and it opens without the internet too."
					: "You can open it now. The rest comes while you use it."
			}
			primary={{
				disabled: !entry,
				label: isHere ? "Open Vault" : "Open Now",
				onPress: openNow,
			}}
			symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
			title={isHere ? `${name} is here` : `Downloading ${name}`}
		>
			{isHere ? <StepNote>The vault is here.</StepNote> : <StepSpinner label={`${percent}%`} />}
		</StepScreen>
	)
}
