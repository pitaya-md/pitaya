import { StepChoice, StepScreen } from "@/components/ui/StepScreen"
import type { StepScheme } from "@/components/ui/stepScreenTypes"
import { useAccount } from "@/features/account/account"
import { openFinishedVault, usesObsidianSettings } from "@/features/onboarding/finishStart"
import { stepAfterQuestions } from "@/features/onboarding/flowRules"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { triggerSelectionHaptic } from "@/utils/haptics"

const CHOICES: {
	detail: string
	scheme: StepScheme
	symbol: "sun" | "moon" | "laptop"
	title: string
}[] = [
		{ detail: "A light page", scheme: "light", symbol: "sun", title: "Light" },
		{ detail: "A dark page", scheme: "dark", symbol: "moon", title: "Dark" },
		{ detail: "Follow this phone", scheme: "system", symbol: "laptop", title: "System" },
	]

export function SchemeScreen() {
	const flow = useAddVault()
	const signedIn = useAccount().account !== null

	async function open() {
		triggerSelectionHaptic()
		const next = stepAfterQuestions({
			isFirst: false,
			signedIn,
			usesObsidianSettings: usesObsidianSettings(flow),
			wantsSync: flow.state.mode === "sync",
		})
		if (next === "protection") {
			pushAddVaultStep("protection")
			return
		}
		await openFinishedVault(flow, { signedIn })
	}

	return (
		<StepScreen
			message="You can change it later, in the Appearance settings."
			primary={{ busy: flow.state.busy, label: "Open Vault", onPress: () => void open() }}
			title="Light or dark?"
		>
			{CHOICES.map((choice) => (
				<StepChoice
					detail={choice.detail}
					key={choice.scheme}
					onPress={() => {
						triggerSelectionHaptic()
						flow.setScheme(choice.scheme)
					}}
					selected={flow.scheme === choice.scheme}
					symbol={{
						name: choice.symbol,
						sf:
							choice.scheme === "light"
								? "sun.max"
								: choice.scheme === "dark"
									? "moon"
									: "circle.lefthalf.filled",
					}}
					title={choice.title}
				/>
			))}
		</StepScreen>
	)
}
