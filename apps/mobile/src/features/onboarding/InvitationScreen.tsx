import { router } from "expo-router"
import { useState } from "react"

import { StepField, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { useAccount } from "@/features/account/account"
import { chooseServer } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import { parsePastedInvite } from "@/features/onboarding/inviteLink"
import { rememberInvite } from "@/features/onboarding/pendingInvite"
import { acceptInvite } from "@/features/vault/serverVaults"

export function InvitationScreen() {
	const signedIn = useAccount().account !== null
	const [link, setLink] = useState("")
	const [busy, setBusy] = useState(false)
	const [problem, setProblem] = useState<string | null>(null)

	async function join() {
		const invite = parsePastedInvite(link)
		if (!invite) {
			setProblem("This is not an invitation link.")
			return
		}
		setBusy(true)
		setProblem(null)
		try {
			if (invite.server) await chooseServer(invite.server)
			if (!signedIn) {
				rememberInvite(invite)
				setBusy(false)
				router.push("/start/browser")
				return
			}
			await acceptInvite(invite.token, invite.linkKey)
			setBusy(false)
			router.replace("/start/vaults")
		} catch (error) {
			setProblem(describeProblem(error))
			setBusy(false)
		}
	}

	return (
		<StepScreen
			message="Paste the link that you were sent. It opens the vault of the person who invited you."
			primary={{ busy, disabled: !link.trim(), label: "Join", onPress: () => void join() }}
			symbol={{ name: "mail", sf: "envelope" }}
			title="Join with an invitation"
		>
			<StepField
				autoFocus
				error={problem}
				onChangeText={setLink}
				onSubmit={() => void join()}
				placeholder="https://sync.example.com/invite/…"
			/>
			<StepNote>The link is used once. Pitaya does not keep it.</StepNote>
		</StepScreen>
	)
}
