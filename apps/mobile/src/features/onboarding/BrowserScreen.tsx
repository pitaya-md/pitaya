import { router } from "expo-router"
import { useState } from "react"

import { StepNote, StepScreen, StepSpinner } from "@/components/ui/StepScreen"
import { signIn, useAccount } from "@/features/account/account"
import { serverLabel, useAccountServer } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import { takeInvite } from "@/features/onboarding/pendingInvite"
import { useAddVault } from "@/features/vault/addVaultContext"
import { acceptInvite } from "@/features/vault/serverVaults"

export function BrowserScreen() {
	const flow = useAddVault()
	const server = useAccountServer()
	const account = useAccount().account
	const [problem, setProblem] = useState<string | null>(null)
	const [busy, setBusy] = useState(false)

	async function open() {
		if (busy) return
		setBusy(true)
		setProblem(null)
		try {
			const signed = account ?? (await signIn("signIn"))
			if (!signed) {
				setBusy(false)
				return
			}
			const invite = takeInvite()
			if (invite) {
				await acceptInvite(invite.token, invite.linkKey)
				setBusy(false)
				router.replace("/start/vaults")
				return
			}
			setBusy(false)
			flow.patch({ mode: null, path: null, remote: null, remoteId: null })
			router.replace(signed.hasKeys ? "/start/vaults" : "/start/keys")
		} catch (error) {
			setProblem(describeProblem(error))
			setBusy(false)
		}
	}

	return (
		<StepScreen
			links={[{ label: "Open the page again", onPress: () => void open() }]}
			message="Sign in or create your account on the page of the server. Pitaya never sees your password."
			primary={{
				busy,
				label: account ? "Continue" : "Open the page",
				onPress: () => void open(),
			}}
			symbol={{ name: "user", sf: "person" }}
			title="Continue in the browser"
		>
			{busy ? <StepSpinner label={`Asking ${serverLabel(server)}`} /> : null}
			{problem ? <StepNote>{problem}</StepNote> : null}
		</StepScreen>
	)
}
