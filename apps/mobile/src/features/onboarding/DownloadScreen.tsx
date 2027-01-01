import { useEffect, useEffectEvent, useRef, useState } from "react"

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
	const [failed, setFailed] = useState(false)

	const open = useEffectEvent(openVault)

	useEffect(() => {
		if (!entry || started.current) return
		started.current = true
		void open()
	}, [entry])

	async function openVault() {
		if (!entry) return
		setFailed(false)
		try {
			await openPreparedVault(entry, {
				hold: flow.base === "/start",
				scheme: flow.isFirst ? flow.scheme : null,
				usesObsidianSettings: false,
			})
		} catch (error) {
			holdStart(false)
			setFailed(true)
			showVaultError("Couldn't open the vault", error)
		}
	}

	function openNow() {
		if (flow.base === "/start") holdStart(false)
		else if (router.canGoBack()) router.back()
	}

	if (failed) {
		return (
			<StepScreen
				message="It did not open. What already came stays on this phone."
				primary={{ label: "Try Again", onPress: () => void openVault() }}
				symbol={{ name: "cloud-off", sf: "icloud.slash" }}
				title={name}
			/>
		)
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
