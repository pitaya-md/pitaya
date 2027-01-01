import { StepChoice, StepNote, StepScreen, StepSpinner } from "@/components/ui/StepScreen"
import { describeProblem } from "@/features/account/problems"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { type ServerVault, useServerVaults } from "@/features/vault/serverVaults"
import { DEVICE_LABEL, useVaultListItems } from "@/features/vault/useVaultListItems"
import { canLinkVault, describeServerVault } from "@/features/vault/vaultStatus"

export function AddVaultRemoteScreen({ first: _first = false }: { first?: boolean }) {
	const flow = useAddVault()
	const { items } = useVaultListItems()
	const { isLoading, problem, vaults } = useServerVaults()

	function describe(vault: ServerVault): string {
		const takenBy = items.find((item) => item.remoteVaultId === vault.id)
		if (takenBy) return `Already on this ${DEVICE_LABEL} as “${takenBy.entry.name}”`
		return describeServerVault(vault)
	}

	if (isLoading && vaults.length === 0) {
		return (
			<StepScreen
				message="Asking the server."
				symbol={{ name: "cloud", sf: "icloud" }}
				title="Your vaults"
			>
				<StepSpinner label="Asking the server" />
			</StepScreen>
		)
	}

	return (
		<StepScreen
			message="The others stay in your account for later."
			symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
			title="Which vault do you want to open?"
		>
			{problem ? <StepNote>{describeProblem(problem)}</StepNote> : null}
			{vaults.map((vault) => {
				const taken = items.some((item) => item.remoteVaultId === vault.id)
				return (
					<StepChoice
						detail={describe(vault)}
						disabled={!canLinkVault(vault) || taken}
						key={vault.id}
						onPress={() => {
							flow.patch({
								mode: "sync",
								name: vault.name,
								path: "download",
								remote: vault,
								remoteId: vault.id,
							})
							pushAddVaultStep(vault.access === "waiting" ? "waiting" : "get")
						}}
						symbol={{ name: "folder", sf: "folder" }}
						title={vault.name}
					/>
				)
			})}
		</StepScreen>
	)
}
