import { getPlatform } from "@pitaya/platform"
import { Stack } from "expo-router"
import { useState } from "react"

import { StepCode, StepField, StepNote, StepScreen, StepToggle } from "@/components/ui/StepScreen"
import { openAccountPage, unlockKeys, useAccount } from "@/features/account/account"
import { describeProblem } from "@/features/account/problems"
import { toast } from "@/features/feedback/useToast"

/** Asks for the password or the recovery key, which opens the private vaults on this device. */
export function KeysForm({ onDone }: { onDone: () => void | Promise<void> }) {
	const { account } = useAccount()
	const [typed, setTyped] = useState("")
	const [busy, setBusy] = useState(false)
	const [problem, setProblem] = useState<string | null>(null)
	const [recoveryKey, setRecoveryKey] = useState<string | null>(null)

	async function submit() {
		if (busy || !typed) return
		setBusy(true)
		setProblem(null)
		try {
			const created = (await unlockKeys(typed)).recoveryKey
			if (created) setRecoveryKey(created)
			else await onDone()
		} catch (error) {
			setProblem(describeProblem(error))
		} finally {
			setBusy(false)
		}
	}

	// The phone core does not expose the forgotten password page of the desktop
	// (`forgotten_password_page` of `sync_client`), so this opens the account page.
	async function forgotPassword() {
		setProblem(null)
		try {
			await openAccountPage()
		} catch (error) {
			setProblem(describeProblem(error))
		}
	}

	if (recoveryKey) return <NewRecoveryKey onDone={onDone} recoveryKey={recoveryKey} />

	return (
		<StepScreen
			links={[{ label: "Forgot Password?", onPress: () => void forgotPassword() }]}
			message={`The password of ${account?.email ?? "your account"}, or its recovery key, opens your private vaults on this device. It is asked once.`}
			primary={{ busy, disabled: !typed, label: "Continue", onPress: () => void submit() }}
			symbol={{ name: "lock", sf: "lock.fill" }}
			title="Enter Your Password"
		>
			<StepField
				autoFocus
				error={problem}
				onChangeText={(value) => {
					setTyped(value)
					setProblem(null)
				}}
				onSubmit={() => void submit()}
				placeholder="Password or recovery key"
				secure
			/>
		</StepScreen>
	)
}

/** The core gives a new key only once, so Done waits for the check. */
function NewRecoveryKey({
	onDone,
	recoveryKey,
}: {
	onDone: () => void | Promise<void>
	recoveryKey: string
}) {
	const [saved, setSaved] = useState(false)
	const [busy, setBusy] = useState(false)
	const [problem, setProblem] = useState<string | null>(null)

	async function finish() {
		setBusy(true)
		setProblem(null)
		try {
			await onDone()
		} catch (error) {
			setProblem(describeProblem(error))
		} finally {
			setBusy(false)
		}
	}

	return (
		<>
			<Stack.Screen options={{ gestureEnabled: false, headerBackVisible: false }} />
			<StepScreen
				links={[
					{
						label: "Copy",
						onPress: () => {
							void getPlatform().clipboard.writeText(recoveryKey)
							toast("Recovery key copied")
						},
					},
				]}
				message="It opens your private vaults if you forget the password. Write it down or keep it in a password manager. Pitaya shows it only once."
				primary={{ busy, disabled: !saved, label: "Done", onPress: () => void finish() }}
				symbol={{ name: "key", sf: "key.fill" }}
				title="Save Your Recovery Key"
			>
				<StepCode value={recoveryKey} />
				<StepToggle label="I saved the key in a safe place" onValueChange={setSaved} value={saved} />
				{problem ? <StepNote>{problem}</StepNote> : null}
			</StepScreen>
		</>
	)
}
