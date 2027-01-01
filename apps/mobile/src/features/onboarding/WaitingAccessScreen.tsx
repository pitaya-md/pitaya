import { router } from "expo-router"

import { StepNote, StepScreen } from "@/components/ui/StepScreen"
import { useAddVault } from "@/features/vault/addVaultContext"

export function WaitingAccessScreen() {
	const flow = useAddVault()
	const name = flow.state.remote?.name ?? "this vault"
	const message = `You are a member of ${name} already. Its key comes by itself when the owner or an admin opens Pitaya.`

	return (
		<StepScreen
			message={message}
			primary={{
				label: "Open Another Vault",
				onPress: () => {
					if (flow.base === "/start") router.replace("/start/vaults")
					else router.back()
				},
			}}
			symbol={{ name: "clock", sf: "clock" }}
			title="Someone has to give you access"
		>
			<StepNote>You can close the app. The vault stays in your list.</StepNote>
		</StepScreen>
	)
}
