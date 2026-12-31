import { Stack } from "expo-router"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { isCloudServer, serverLabel, useAccountServer } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import { useHostedSyncEntitlement } from "@/features/billing/billingAdapter"
import { openSettings } from "@/features/navigation/routes"
import { FormButton, FormCheckRow, FormTextField } from "@/features/onboarding/FormControls"
import { AddVaultCancelButton } from "@/features/vault/AddVaultCancelButton"
import { finishLocalVault, finishSyncedVault } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep, useCloseAddVault } from "@/features/vault/addVaultNavigation"
import { isNewRemote, localVaultName, NEW_REMOTE } from "@/features/vault/addVaultState"
import { ProtectionSection } from "@/features/vault/ProtectionSection"
import { type ServerVault, useServerVaults } from "@/features/vault/serverVaults"
import { DEVICE_LABEL, useVaultListItems } from "@/features/vault/useVaultListItems"
import { canLinkVault, describeServerVault } from "@/features/vault/vaultStatus"

export function AddVaultRemoteScreen({ first = false }: { first?: boolean }) {
	const { patch, state } = useAddVault()
	const close = useCloseAddVault()
	const { locked: planLocked } = useHostedSyncEntitlement()
	const { items } = useVaultListItems()
	const server = useAccountServer()
	const { isLoading, problem, vaults } = useServerVaults()
	const isDownload = state.path === "download"
	const locked = planLocked && isCloudServer(server)
	const serverName = serverLabel(server)
	const isNew = isNewRemote(state)
	const name = localVaultName(state)
	const picked = vaults.find((vault) => vault.id === state.remoteId) ?? null

	async function keepLocal() {
		if (await finishLocalVault(state, patch)) pushAddVaultStep("done")
	}

	async function startSync() {
		const result = await finishSyncedVault({ ...state, remote: picked }, patch)
		if (result !== "failed") pushAddVaultStep(result)
	}

	function describe(vault: ServerVault): string {
		const takenBy = items.find((item) => item.remoteVaultId === vault.id)
		if (takenBy) return `Already on this ${DEVICE_LABEL} as “${takenBy.entry.name}”`
		return describeServerVault(vault)
	}

	return (
		<>
			<Stack.Screen options={{ title: isDownload ? "Get a vault" : "Remote vault" }} />
			{first ? <AddVaultCancelButton /> : null}
			<NativeForm>
				{locked ? (
					<FormSection footer={`Syncing with ${serverName} needs Hosted Sync.`}>
						<FormRow
							chevron
							icon={{ name: "star", sf: "star" }}
							onPress={() => {
								close()
								openSettings("plan")
							}}
							title="See plans"
						/>
					</FormSection>
				) : null}
				<FormSection
					footer={problem ? describeProblem(problem) : undefined}
					title={`Vaults on ${serverName}`}
				>
					{isLoading && vaults.length === 0 ? <FormRow disabled title="Loading…" /> : null}
					{vaults.map((vault) => (
						<FormCheckRow
							checked={state.remoteId === vault.id}
							disabled={
								locked ||
								!canLinkVault(vault) ||
								items.some((item) => item.remoteVaultId === vault.id)
							}
							key={vault.id}
							onPress={() => patch({ remoteId: vault.id })}
							subtitle={describe(vault)}
							title={vault.name}
						/>
					))}
					{isDownload ? null : (
						<FormCheckRow
							checked={isNew}
							disabled={locked}
							onPress={() =>
								patch({
									newRemoteName: state.newRemoteName || name,
									remoteId: NEW_REMOTE,
								})
							}
							subtitle={`Upload this vault to ${serverName}`}
							title="Create a new remote vault"
						/>
					)}
				</FormSection>
				{isNew ? (
					<FormSection title="Remote name">
						<FormTextField
							autoCapitalize="words"
							defaultValue={state.newRemoteName}
							label="Remote name"
							onChangeText={(newRemoteName) => patch({ newRemoteName })}
						/>
					</FormSection>
				) : null}
				{isNew ? (
					<ProtectionSection
						disabled={locked}
						onChange={(protection) => patch({ protection })}
						value={state.protection}
					/>
				) : null}
				<FormSection>
					<FormButton
						disabled={locked || state.busy || !(isNew ? state.newRemoteName.trim() : picked)}
						label={isDownload ? "Download" : isNew ? "Create and sync" : "Sync"}
						onPress={() => void startSync()}
					/>
					{isDownload ? null : (
						<FormButton
							disabled={state.busy}
							label={`Keep on this ${DEVICE_LABEL} instead`}
							onPress={() => void keepLocal()}
							variant="plain"
						/>
					)}
				</FormSection>
			</NativeForm>
		</>
	)
}
