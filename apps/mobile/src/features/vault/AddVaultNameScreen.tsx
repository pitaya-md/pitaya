import { useAccount } from "@/features/account/account"
import { StepField, StepScreen } from "@/components/ui/StepScreen"
import { stepAfterName } from "@/features/onboarding/flowRules"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"

export function AddVaultNameScreen() {
	const { isFirst, patch, state } = useAddVault()
	const signedIn = useAccount().account !== null
	const canContinue = state.name.trim().length > 0

	function next() {
		if (!canContinue) return
		const step = stepAfterName(isFirst, signedIn)
		if (step === "scheme") patch({ mode: "keep" })
		pushAddVaultStep(step === "sync" ? "sync" : step === "scheme" ? "scheme" : "done")
	}

	return (
		<StepScreen
			message="It is a normal folder. You can change its name later."
			primary={{ disabled: !canContinue, label: "Continue", onPress: next }}
			symbol={{ name: "folder-plus", sf: "folder.badge.plus" }}
			title="Create your vault"
		>
			<StepField
				autoFocus={state.path !== "open"}
				onChangeText={(name) => patch({ name })}
				onSubmit={next}
				placeholder="Vault name"
			/>
		</StepScreen>
	)
}
