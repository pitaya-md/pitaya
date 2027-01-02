import { useEffect, useSyncExternalStore } from "react"

import { type DatabasePreset, readDatabasePreset } from "@/platform/databases"
import {
	fetchTeamTemplate,
	listTeamTemplates,
	readSharedPreset,
	readTeamTemplate,
	readTemplates,
	type SharedTemplate,
	type Template,
	type TemplateList,
	type TemplateSource,
} from "@/platform/templates"
import { useAuthStore } from "@/stores/authStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useVaultStore } from "@/stores/vaultStore"
import { oneAtATime } from "@/utils/oneAtATime"

/** A database that someone of the team shared. */
export interface TeamDatabase extends DatabasePreset {
	groupName: string | null
	ownerName: string
}

interface TemplatesState extends TemplateList {
	loading: boolean
	teamDatabases: TeamDatabase[]
}

const empty: TemplatesState = {
	loading: true,
	recent: [],
	shares: {},
	teamDatabases: [],
	templates: [],
}
const listeners = new Set<() => void>()
/** What the server gave, by its id and version. A new version has another content. */
const contents = new Map<string, string>()
let teamNotes = new Map<string, TemplateSource>()
let state = empty

function setState(next: Partial<TemplatesState>): void {
	state = { ...state, ...next }
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function getTemplates(): TemplatesState {
	return state
}

export function useTemplates(): TemplatesState {
	return useSyncExternalStore(subscribe, getTemplates, getTemplates)
}

/** One of the team brings the text that the server has. */
export function getTemplateSource(template: Template): TemplateSource {
	return teamNotes.get(template.id) ?? { template }
}

/** Reads the templates that the vault has on the disk now. */
export const refreshTemplates = oneAtATime(async () => {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	try {
		const team = [...teamNotes.values()].map(({ template }) => template)
		const list = await readTemplates(vaultPath, team)
		if (useVaultStore.getState().vault?.path === vaultPath) setState({ ...list, loading: false })
	} catch (error) {
		setState({ loading: false })
		throw error
	}
})

export function getLinkedVaultId(): string | null {
	const { syncConfig } = useRemoteVaultStore.getState()
	return syncConfig.enabled ? syncConfig.remoteVaultId : null
}

async function fetchContent(vaultId: string, { id, version }: SharedTemplate): Promise<string> {
	const key = `${id}:${version}`
	const content = contents.get(key) ?? (await fetchTeamTemplate(vaultId, id))
	contents.set(key, content)
	return content
}

function readTeamDatabase(content: string, shared: SharedTemplate): TeamDatabase | null {
	const text = readSharedPreset(content)
	const preset = text === null ? null : readDatabasePreset(text)
	if (!preset) return null
	const { groupName, id, name, ownerName } = shared
	return { ...preset, groupName, id: `team-${id}`, name, ownerName }
}

/** Reads what others of the team share with this vault. */
export const refreshTeamTemplates = oneAtATime(async () => {
	const vaultPath = useVaultStore.getState().vault?.path
	const vaultId = getLinkedVaultId()
	const notes = new Map<string, TemplateSource>()
	const teamDatabases: TeamDatabase[] = []
	if (vaultId && useAuthStore.getState().user) {
		const mine = new Set(Object.values(state.shares).map(({ shareId }) => shareId))
		const team = (await listTeamTemplates(vaultId)).filter(({ id }) => !mine.has(id))
		await Promise.all(
			team.map(async (shared) => {
				try {
					const content = await fetchContent(vaultId, shared)
					const note = shared.kind === "note" ? readTeamTemplate(content, shared) : null
					const database = shared.kind === "database" ? readTeamDatabase(content, shared) : null
					if (note) notes.set(note.template.id, note)
					if (database) teamDatabases.push(database)
				} catch (error) {
					console.warn("[templates] one of the team was not read:", error)
				}
			}),
		)
	}
	if (useVaultStore.getState().vault?.path !== vaultPath) return
	teamDatabases.sort((a, b) => a.name.localeCompare(b.name))
	teamNotes = notes
	setState({ teamDatabases })
	await refreshTemplates()
})

/** Reads all of them again, and shows those of the vault before the server answers. */
export function loadTemplates(): void {
	refreshTemplates()
		.then(refreshTeamTemplates)
		.catch((error: unknown) => console.warn("[templates] they were not read:", error))
}

export function useLoadedTemplates(): TemplatesState {
	const vaultPath = useVaultStore((current) => current.vault?.path)
	useEffect(() => {
		if (vaultPath) loadTemplates()
	}, [vaultPath])
	return useTemplates()
}

useVaultStore.subscribe((vault, previous) => {
	if (vault.vault?.path === previous.vault?.path) return
	teamNotes = new Map()
	setState(empty)
})
