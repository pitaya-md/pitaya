import { useAccount } from "@/features/account/account"
import { StepChoice, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { stepWhenReady } from "@/features/onboarding/flowRules"
import { openPreparedVault } from "@/features/onboarding/openPreparedVault"
import { finishLocalVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"
import { showVaultError } from "@/features/vault/vaultErrors"

export function AddVaultSyncScreen() {
	const flow = useAddVault()
	const signedIn = useAccount().account !== null
	const { patch, state } = flow

	async function keepHere() {
		patch({ mode: "keep" })
		const next = stepWhenReady({
			isFirst: flow.isFirst,
			signedIn,
			usesObsidianSettings: flow.contents?.isObsidian === true && flow.usesObsidian,
			wantsSync: false,
		})
		if (next === "scheme") {
			pushAddVaultStep("scheme")
			return
		}
		const entry = await finishLocalVault({ ...state, mode: "keep" }, patch)
		if (!entry) return
		if (flow.isFirst) {
			try {
				await openPreparedVault(entry, {
					scheme: flow.scheme,
					usesObsidianSettings: flow.contents?.isObsidian === true && flow.usesObsidian,
				})
			} catch (error) {
				showVaultError("Couldn't open the vault", error)
			}
			return
		}
		pushAddVaultStep("done")
	}

	return (
		<StepScreen
			message="Otherwise the notes are only on this phone. You can turn on sync at any time."
			symbol={{ name: "cloud", sf: "icloud" }}
			title="Sync this vault?"
		>
			<StepChoice
				detail="Plain Markdown files"
				onPress={() => void keepHere()}
				selected={state.mode === "keep"}
				title={`Keep it on this ${DEVICE_LABEL}`}
			/>
			<StepChoice
				detail={signedIn ? "Link it to a vault in your account" : "Sign in to link it to your account"}
				onPress={() => {
					patch({ mode: "sync" })
					pushAddVaultStep("remote")
				}}
				selected={state.mode === "sync"}
				title="Sync it"
			/>
			<StepNote>You can turn sync on or off later.</StepNote>
		</StepScreen>
	)
}
