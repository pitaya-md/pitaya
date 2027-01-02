import { router, Stack } from "expo-router"
import { useState } from "react"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { getAccountServer, serverLabel, useAccountServer } from "@/features/account/accountServer"
import { KeysForm } from "@/features/account/KeysForm"
import { describeProblem } from "@/features/account/problems"
import { toast } from "@/features/feedback/useToast"
import { FormCheckRow } from "@/features/onboarding/FormControls"
import { FormTextField } from "@/features/sync/FormControls"
import { NEW_REMOTE } from "@/features/vault/addVaultState"
import { ProtectionSection } from "@/features/vault/ProtectionSection"
import {
	openNewServerVault,
	openServerVault,
	type Protection,
	type ServerVault,
	useServerVaults,
} from "@/features/vault/serverVaults"
import { canLinkVault, describeServerVault } from "@/features/vault/vaultStatus"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useVaultStore } from "@/stores/vaultStore"
import { linkVaultFolder } from "@/vault/addVault"

export function LinkVaultChooseScreen() {
	const vault = useVaultStore((state) => state.vault)
	const linkedVaultId = useRemoteVaultStore((state) => state.linkedVaultId)
	const server = serverLabel(useAccountServer())
	const { isLoading, problem, vaults } = useServerVaults()
	const [pickId, setPickId] = useState<string | null>(null)
	const [newName, setNewName] = useState(vault?.name ?? "")
	const [protection, setProtection] = useState<Protection>("standard")
	const [error, setError] = useState<string | null>(null)
	const [busy, setBusy] = useState(false)
	const [needsKeys, setNeedsKeys] = useState(false)

	const isTaken = (remote: ServerVault) => remote.id === linkedVaultId || !canLinkVault(remote)
	const selectedId = pickId ?? vaults.find((remote) => !isTaken(remote))?.id ?? NEW_REMOTE
	const picked = vaults.find((remote) => remote.id === selectedId)
	const isNew = selectedId === NEW_REMOTE

	const pick = (id: string) => {
		setPickId(id)
		setError(null)
	}

	const link = async () => {
		if (!vault || busy) return
		setBusy(true)
		setError(null)
		try {
			const name = newName.trim() || vault.name
			const remote = picked
				? await openServerVault(picked)
				: await openNewServerVault({ name, protection })
			setNeedsKeys(!remote)
			if (!remote) return
			pick(remote.id)
			await linkVaultFolder(vault.path, remote.id, getAccountServer())
			toast(
				remote.access === "waiting"
					? `Linked to ${remote.name}. Sync starts once its key is shared with you.`
					: `Linked to ${remote.name}. The first sync is running.`,
			)
			if (router.canGoBack()) router.back()
		} catch (linkError) {
			setNeedsKeys(false)
			setError(describeProblem(linkError))
		} finally {
			setBusy(false)
		}
	}

	if (needsKeys) {
		return (
			<>
				<Stack.Screen options={{ headerLargeTitleEnabled: false, title: "" }} />
				<KeysForm onDone={link} />
			</>
		)
	}

	return (
		<>
			<Stack.Screen
				options={{
					gestureEnabled: true,
					headerBackVisible: true,
					headerLargeTitleEnabled: false,
					title: "Link vault",
				}}
			/>
			<NativeForm>
				<FormSection
					footer={error ?? (problem ? describeProblem(problem) : undefined)}
					title={`Vaults on ${server}`}
				>
					{isLoading && vaults.length === 0 ? <FormRow disabled title="Loading…" /> : null}
					{vaults.map((remote) => (
						<FormCheckRow
							checked={remote.id === selectedId}
							disabled={isTaken(remote)}
							key={remote.id}
							onPress={() => pick(remote.id)}
							subtitle={
								remote.id === linkedVaultId ? "Linked to this vault" : describeServerVault(remote)
							}
							title={remote.name}
						/>
					))}
					<FormCheckRow
						checked={isNew}
						onPress={() => pick(NEW_REMOTE)}
						subtitle={`Upload this vault to ${server}`}
						title="Create a new remote vault"
					/>
				</FormSection>
				{isNew ? (
					<FormSection title="Name">
						<FormTextField initialValue={newName} onChangeText={setNewName} placeholder="Notes" />
					</FormSection>
				) : null}
				{isNew ? <ProtectionSection onChange={setProtection} value={protection} /> : null}
				<FormSection>
					<FormRow
						disabled={busy || !(isNew || picked)}
						onPress={() => void link()}
						tint
						title={busy ? "Linking…" : isNew ? "Create and link" : "Link"}
					/>
				</FormSection>
			</NativeForm>
		</>
	)
}
