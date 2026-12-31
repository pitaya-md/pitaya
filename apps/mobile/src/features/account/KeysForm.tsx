import { useState } from "react"
import { Alert } from "react-native"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { unlockKeys, useAccount } from "@/features/account/account"
import { describeProblem } from "@/features/account/problems"
import { RecoveryKeySection } from "@/features/account/RecoveryKeySection"
import { FormTextField } from "@/features/sync/FormControls"

/** Asks for the password or the recovery key, which opens the private vaults on this device. */
export function KeysForm({ onDone }: { onDone: () => void }) {
	const { account } = useAccount()
	const [typed, setTyped] = useState("")
	const [busy, setBusy] = useState(false)
	const [recoveryKey, setRecoveryKey] = useState<string | null>(null)

	async function submit() {
		if (busy || !typed) return
		setBusy(true)
		try {
			const created = (await unlockKeys(typed)).recoveryKey
			if (created) setRecoveryKey(created)
			else onDone()
		} catch (error) {
			Alert.alert("Couldn't unlock", describeProblem(error))
		} finally {
			setBusy(false)
		}
	}

	if (recoveryKey) {
		return (
			<NativeForm>
				<RecoveryKeySection onDone={onDone} recoveryKey={recoveryKey} />
			</NativeForm>
		)
	}

	return (
		<NativeForm>
			<FormSection
				footer={`The password of ${account?.email ?? "your account"}, or its recovery key, opens your private vaults on this device. It is asked once.`}
				title="Password or recovery key"
			>
				<FormTextField
					autoFocus
					onChangeText={setTyped}
					onSubmit={() => void submit()}
					placeholder="Password or recovery key"
					secure
				/>
			</FormSection>
			<FormSection>
				<FormRow
					disabled={busy || !typed}
					onPress={() => void submit()}
					tint
					title={busy ? "Unlocking…" : "Unlock"}
				/>
			</FormSection>
		</NativeForm>
	)
}
