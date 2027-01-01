import {
	getLinkedRemoteVaultId,
	shareDatabaseTemplate,
	useMembersStore,
	useVaultStore,
} from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"

import type {
	ShareGroup,
	ShareSubject,
	ShareTemplateInput,
	ShareTemplateOutcome,
} from "@/features/share/shareTypes"
import { readDatabasePage, readSharedDatabase } from "@/platform/databases"

/** `null` when the folder is not a database. */
export async function loadShareSubject(folderPath: string): Promise<ShareSubject | null> {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return null
	const page = await readDatabasePage(vaultPath, folderPath, null, "")
	if (!page) return null
	const all = { hasExamples: true, hasTemplates: true, hint: null }
	const preset = await readSharedDatabase(vaultPath, folderPath, all)
	return {
		description: preset.hint,
		propertyCount: preset.propertyCount,
		rowTemplateNames: page.templates.map((template) => template.name),
		sampleCount: preset.sampleCount,
		viewNames: page.views.map((view) => view.name),
	}
}

export function loadShareGroups(vaultName: string): ShareGroup[] {
	const { groups, members } = useMembersStore.getState()
	return [
		...groups.map((group) => ({
			id: group.id,
			memberCount: group.memberIds.length,
			name: group.name,
		})),
		{ id: null, memberCount: members.length, name: `Everyone in ${vaultName}` },
	]
}

export async function publishTemplate(
	input: ShareTemplateInput,
	groupName: string | null,
): Promise<ShareTemplateOutcome> {
	const vault = useVaultStore.getState().vault
	if (!vault || !input.folderPath) throw new Error("Choose a database to share.")
	if (getLinkedRemoteVaultId() === null) throw new Error("Link this vault to share templates.")
	const preset = await readSharedDatabase(vault.path, input.folderPath, {
		hasExamples: input.includeSamples,
		hasTemplates: input.includeRowTemplates,
		hint: input.description,
	})
	const info = await shareDatabaseTemplate(vault, input.folderPath, input.name, preset.text, {
		audience: input.audience,
		description: input.description,
		groupId: input.groupId,
		includeSamples: input.includeSamples,
	})
	return {
		audience: info.audience,
		groupName: info.groupName ?? groupName,
		link: info.link,
		name: info.name,
	}
}

export async function copyShareLink(link: string): Promise<void> {
	await getPlatform().clipboard.writeText(link)
}
