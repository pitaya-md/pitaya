import { StepChoice, StepScreen } from "@/components/ui/StepScreen"
import type { StepScheme } from "@/components/ui/stepScreenTypes"
import { openPreparedVault } from "@/features/onboarding/openPreparedVault"
import { finishLocalVault, finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { showVaultError } from "@/features/vault/vaultErrors"
import { triggerSelectionHaptic } from "@/utils/haptics"

const CHOICES: { detail: string; scheme: StepScheme; symbol: "sun" | "moon" | "laptop"; title: string }[] =
	[
		{ detail: "A light page", scheme: "light", symbol: "sun", title: "Light" },
		{ detail: "A dark page", scheme: "dark", symbol: "moon", title: "Dark" },
		{ detail: "Follow this phone", scheme: "system", symbol: "laptop", title: "System" },
	]

export function SchemeScreen() {
	const flow = useAddVault()

	async function open() {
		triggerSelectionHaptic()
		try {
			let entry = flow.state.entry
			if (flow.state.mode === "sync" && !entry) {
				const finished = await finishSyncedVault(flow.state, flow.patch)
				if (finished.result === "keys") {
					pushAddVaultStep("keys")
					return
				}
				if (finished.result !== "done" || !finished.entry) return
				entry = finished.entry
			}
			if (!entry) entry = await finishLocalVault(flow.state, flow.patch)
			if (!entry) return
			if (flow.state.mode === "sync") {
				flow.patch({ entry })
				pushAddVaultStep("download")
				return
			}
			await openPreparedVault(entry, {
				scheme: flow.scheme,
				usesObsidianSettings: flow.contents?.isObsidian === true && flow.usesObsidian,
			})
		} catch (error) {
			showVaultError("Couldn't open the vault", error)
		}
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
						sf: choice.scheme === "light" ? "sun.max" : choice.scheme === "dark" ? "moon" : "circle.lefthalf.filled",
					}}
					title={choice.title}
				/>
			))}
		</StepScreen>
	)
}
