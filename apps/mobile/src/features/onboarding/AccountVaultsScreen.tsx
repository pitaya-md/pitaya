import { router } from "expo-router"

import { StepChoice, StepNote, StepScreen, StepSpinner } from "@/components/ui/StepScreen"
import { signOut, useAccount } from "@/features/account/account"
import { describeProblem } from "@/features/account/problems"
import { listPendingInvites, unconfirmedEmail } from "@/features/onboarding/unwired"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { useServerVaults } from "@/features/vault/serverVaults"
import { describeServerVault } from "@/features/vault/vaultStatus"

export function AccountVaultsScreen() {
	const account = useAccount().account
	const flow = useAddVault()
	const { isLoading, problem, refresh, vaults } = useServerVaults()
	const invites = listPendingInvites()
	const email = unconfirmedEmail()

	if (!account) {
		return (
			<StepScreen
				primary={{ label: "Sign in", onPress: () => router.push("/start/browser") }}
				symbol={{ name: "user", sf: "person" }}
				title="Sign in to see your vaults"
			/>
		)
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

	if (problem && vaults.length === 0) {
		return (
			<StepScreen
				message="The list of your vaults did not load."
				primary={{ label: "Try Again", onPress: () => void refresh() }}
				symbol={{ name: "cloud-off", sf: "icloud.slash" }}
				title="This did not work"
			>
				<StepNote>{describeProblem(problem)}</StepNote>
			</StepScreen>
		)
	}

	return (
		<StepScreen
			links={[{ label: "Sign Out", onPress: () => void signOut() }]}
			message={
				vaults.length === 0
					? "It has no vaults yet. Start one here, and invite other people later."
					: "The others stay in your account for later."
			}
			symbol={{ name: "cloud", sf: "icloud" }}
			title={vaults.length === 0 ? "Your account is ready" : "Which vault do you want to open?"}
		>
			{vaults.map((vault) => (
				<StepChoice
					detail={describeServerVault(vault)}
					key={vault.id}
					onPress={() => {
						if (vault.access === "locked" || !account.hasKeys) {
							router.push("/start/keys")
							return
						}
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
			))}
			{invites.status === "unsupported" ? null : null}
			{email.status === "unsupported" ? null : null}
			<StepChoice
				detail="Start from nothing, with the name that you want"
				onPress={() => {
					flow.patch({
						entry: null,
						folder: null,
						mode: "sync",
						name: "",
						path: "create",
						remoteId: null,
					})
					pushAddVaultStep("name")
				}}
				symbol={{ name: "plus", sf: "plus" }}
				title="Create a new vault"
			/>
			<StepChoice
				detail="For notes and documents that you already have"
				onPress={() => router.push("/start/local")}
				symbol={{ name: "folder-open", sf: "folder" }}
				title="Open a folder"
			/>
			<StepNote>{account.email}</StepNote>
		</StepScreen>
	)
}
