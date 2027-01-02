import { Stack } from "expo-router"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import {
	dismissSheet,
	openConflict,
	openSettings,
	openVersionHistory,
} from "@/features/navigation/routes"
import { syncNow } from "@/features/sync/syncAdapter"
import { useSyncConflicts, useSyncStatusPresentation } from "@/features/sync/syncStatus"
import { useEditorStore } from "@/stores/editorStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useSyncStore } from "@/stores/syncStore"
import { useVaultStore } from "@/stores/vaultStore"
import { formatLastSyncedAt } from "@/sync/presentation"
import { getSyncServerLabel } from "@/sync/serverConfig"
import { getBaseName } from "@/utils/paths"

function after(action: () => void): () => void {
	return () => {
		dismissSheet()
		action()
	}
}

export function SyncSheet() {
	const presentation = useSyncStatusPresentation()
	const conflicts = useSyncConflicts()
	const lastSyncedAt = useSyncStore((state) => state.lastSyncedAt)
	const syncConfig = useRemoteVaultStore((state) => state.syncConfig)
	const linkedVaultId = useRemoteVaultStore((state) => state.linkedVaultId)
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const activeFilePath = useEditorStore((state) => state.activeFilePath)

	if (!linkedVaultId) {
		return (
			<>
				<Stack.Screen options={{ title: "Sync" }} />
				<NativeForm>
					<FormSection footer="Link this vault to a vault in your account to sync it with your other devices.">
						<FormRow
							icon={{ name: "cloud-off", sf: "icloud.slash" }}
							title="This vault isn't synced"
						/>
						<FormRow onPress={after(() => openSettings("sync/link"))} tint title="Set up sync" />
					</FormSection>
				</NativeForm>
			</>
		)
	}

	return (
		<>
			<Stack.Screen options={{ title: "Sync" }} />
			<NativeForm>
				<FormSection footer={presentation.reason}>
					<FormRow
						icon={presentation.icon}
						subtitle={`Synced ${formatLastSyncedAt(lastSyncedAt).toLowerCase()} · ${getSyncServerLabel(syncConfig)}`}
						title={presentation.label}
					/>
					<FormRow
						disabled={presentation.busy || !syncConfig.enabled}
						icon={{ name: "reload", sf: "arrow.triangle.2.circlepath" }}
						onPress={() => {
							void syncNow().catch(() => toast("Could not start sync"))
						}}
						tint
						title="Sync now"
					/>
				</FormSection>
				{conflicts.length > 0 ? (
					<FormSection
						footer="These notes changed here and on another device. Choose which version to keep."
						title={`Conflicts (${conflicts.length})`}
					>
						{conflicts.map((conflict) => (
							<FormRow
								chevron
								icon={{ name: "triangle-warning", sf: "exclamationmark.triangle.fill" }}
								key={conflict.relativePath}
								onPress={after(() => openConflict(conflict.filePath))}
								subtitle={conflict.relativePath}
								title={conflict.name}
							/>
						))}
					</FormSection>
				) : null}
				<FormSection title="History">
					{activeFilePath && vaultPath && activeFilePath.startsWith(vaultPath) ? (
						<FormRow
							chevron
							icon={{ name: "history", sf: "clock.arrow.circlepath" }}
							onPress={after(() => openVersionHistory(activeFilePath))}
							subtitle={getBaseName(activeFilePath).replace(/\.md$/iu, "")}
							title="Version history"
						/>
					) : null}
					<FormRow
						chevron
						icon={{ name: "clipboard-list", sf: "list.bullet.rectangle" }}
						onPress={after(() => openSettings("sync-logs"))}
						title="Sync logs"
					/>
					<FormRow
						chevron
						icon={{ name: "trash", sf: "trash" }}
						onPress={after(() => openSettings("deleted-notes"))}
						title="Deleted notes"
					/>
				</FormSection>
				<FormSection>
					<FormRow
						chevron
						icon={{ name: "settings", sf: "gearshape" }}
						onPress={after(() => openSettings("sync"))}
						title="Sync settings"
					/>
				</FormSection>
			</NativeForm>
		</>
	)
}
