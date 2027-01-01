import { StepChoice, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { useAccount } from "@/features/account/account"
import { openFinishedVault } from "@/features/onboarding/finishStart"
import { finishLocalVault, finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { localVaultName, NEW_REMOTE } from "@/features/vault/addVaultState"
import type { Protection } from "@/features/vault/serverVaults"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"

const OPTIONS: { description: string; label: string; value: Protection }[] = [
	{
		description:
			"Whoever runs the server can read your notes. A forgotten password does not cost you the vault.",
		label: "Standard",
		value: "standard",
	},
	{
		description:
			"Notes are encrypted here, with a key that the server does not keep. Without the password and the recovery key, nobody can open them again.",
		label: "Private",
		value: "private",
	},
]

export function ProtectionScreen() {
	const flow = useAddVault()
	const signedIn = useAccount().account !== null
	const name = localVaultName(flow.state) || "this vault"

	async function continueOn() {
		flow.patch({
			mode: "sync",
			newRemoteName: flow.state.newRemoteName || name,
			remoteId: NEW_REMOTE,
		})
		const finished = await finishSyncedVault(
			{
				...flow.state,
				mode: "sync",
				newRemoteName: flow.state.newRemoteName || name,
				remoteId: NEW_REMOTE,
			},
			flow.patch,
		)
		if (finished.result === "keys") {
			pushAddVaultStep("keys")
			return
		}
		if (finished.result !== "done" || !finished.entry) return
		flow.patch({ entry: finished.entry })
		pushAddVaultStep("download")
	}

	async function stayHere() {
		flow.patch({ mode: "keep" })
		const entry = await finishLocalVault({ ...flow.state, mode: "keep" }, flow.patch)
		if (!entry) return
		await openFinishedVault(
			{ ...flow, state: { ...flow.state, entry, mode: "keep" } },
			{ signedIn },
		)
	}

	return (
		<StepScreen
			links={[
				{
					disabled: flow.state.busy,
					label: `Start only on this ${DEVICE_LABEL}`,
					onPress: () => void stayHere(),
				},
			]}
			message={`“${name}” will open on your other devices too.`}
			primary={{
				busy: flow.state.busy,
				label: "Continue",
				onPress: () => void continueOn(),
			}}
			symbol={{ name: "lock", sf: "lock" }}
			title="How do you want to protect it?"
		>
			{OPTIONS.map((option) => (
				<StepChoice
					detail={option.description}
					disabled={flow.state.busy}
					key={option.value}
					onPress={() => flow.patch({ protection: option.value })}
					selected={flow.state.protection === option.value}
					title={option.label}
				/>
			))}
			<StepNote>To change this later, Pitaya makes a new vault and sends the notes again.</StepNote>
		</StepScreen>
	)
}
