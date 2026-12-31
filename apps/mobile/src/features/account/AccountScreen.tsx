import { Alert } from "react-native"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { openAccountPage, signOut, useAccount } from "@/features/account/account"
import { isCloudServer, serverLabel } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import { SignInSection } from "@/features/account/SignInSection"
import { useHostedSyncEntitlement } from "@/features/billing/billingAdapter"
import { toast } from "@/features/feedback/useToast"
import { openSettings } from "@/features/navigation/routes"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"

async function runSignOut(everywhere: boolean): Promise<void> {
	try {
		await signOut({ everywhere })
		toast(everywhere ? "Signed out everywhere" : "Signed out")
	} catch (error) {
		Alert.alert(
			`Signed out of this ${DEVICE_LABEL}`,
			`The server doesn't know it yet. ${describeProblem(error)}`,
		)
	}
}

function confirmSignOut(everywhere: boolean): void {
	const where = everywhere ? "Every device" : `This ${DEVICE_LABEL}`
	Alert.alert(
		everywhere ? "Sign out everywhere?" : "Sign out of Pitaya?",
		`${where} stops syncing until you sign in again. Your vaults stay on each device.`,
		[
			{ style: "cancel", text: "Cancel" },
			{ onPress: () => void runSignOut(everywhere), style: "destructive", text: "Sign out" },
		],
	)
}

async function manageAccount(): Promise<void> {
	try {
		await openAccountPage()
	} catch (error) {
		Alert.alert("Couldn't open your account", describeProblem(error))
	}
}

export function AccountScreen() {
	const { account, isLoading, problem, server } = useAccount()
	const { planLabel } = useHostedSyncEntitlement()

	if (!account) {
		return (
			<NativeForm>
				{isLoading ? (
					<FormSection>
						<FormRow disabled title="Loading…" />
					</FormSection>
				) : (
					<SignInSection
						footer={
							problem
								? describeProblem(problem)
								: "An account syncs your vaults between devices and lets you share notes. Use Pitaya Cloud or your own server."
						}
					/>
				)}
			</NativeForm>
		)
	}

	return (
		<NativeForm>
			<FormSection footer="Your name, email, password, recovery key and devices are on a page of the server.">
				<FormRow
					icon={{ name: "circle-user", sf: "person.crop.circle.fill" }}
					subtitle={account.email}
					title={account.displayName ?? account.email}
				/>
				<FormRow onPress={() => void manageAccount()} tint title="Manage account" />
			</FormSection>
			<FormSection
				footer={
					isCloudServer(server) ? undefined : "Your own server. Sync is free and has no plan."
				}
				title="Server"
			>
				<FormRow title="Server" value={serverLabel(server)} />
				{isCloudServer(server) ? (
					<FormRow chevron onPress={() => openSettings("plan")} title="Plan" value={planLabel} />
				) : null}
			</FormSection>
			{account.hasKeys ? null : (
				<FormSection footer="Only you and the people you invite can read a private vault, so this device needs your password or recovery key once.">
					<FormRow
						chevron
						icon={{ name: "lock", sf: "lock" }}
						onPress={() => openSettings("keys")}
						title="Unlock private vaults"
					/>
				</FormSection>
			)}
			<FormSection footer="To use another server, sign out and sign in again.">
				<FormRow destructive onPress={() => confirmSignOut(false)} title="Sign out" />
				<FormRow destructive onPress={() => confirmSignOut(true)} title="Sign out everywhere" />
			</FormSection>
		</NativeForm>
	)
}
