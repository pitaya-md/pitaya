import { getPlatform } from "@pitaya/platform"
import { VAULT_FILES } from "@pitaya/platform/utils"
import { create } from "zustand"
import { noteCache } from "../noteCache"
import { useTagsStore } from "../stores/tagsStore"
import { subscribeVaultIndexChanges, useVaultStore } from "../stores/vaultStore"
import { changesFileHere } from "../sync/activity"

const FIRST_READ_DELAY_MS = 1000
const CHANGE_DELAY_MS = 300
const WATCHED_FILES: readonly (string | undefined)[] = [
	VAULT_FILES.propertySchema,
	VAULT_FILES.taskInbox,
]

export interface NoteIndexState {
	/** The vault whose tags are in their store. */
	vaultPath: string | null
	/** Grows when the notes may say something else. */
	version: number
}

export const useNoteIndexStore = create<NoteIndexState>()(() => ({ vaultPath: null, version: 0 }))

/** Reads again what the notes have. Edits of tags do it on their own. */
async function refreshNoteIndex(): Promise<void> {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	await useTagsStore.getState().refresh()
	if (useVaultStore.getState().vault?.path !== vaultPath) return
	useNoteIndexStore.setState(({ version }) => ({ vaultPath, version: version + 1 }))
}

export function startNoteIndex(): () => void {
	let timer: ReturnType<typeof setTimeout> | null = null
	const refreshSoon = (delay = CHANGE_DELAY_MS) => {
		if (timer) clearTimeout(timer)
		timer = setTimeout(() => {
			timer = null
			refreshNoteIndex().catch((error) => console.warn("[notes] the index was not read:", error))
		}, delay)
	}
	if (useVaultStore.getState().vault) refreshSoon(FIRST_READ_DELAY_MS)
	const unsubscribes = [
		useVaultStore.subscribe((state, previous) => {
			if (state.vault?.path === previous.vault?.path) return
			useNoteIndexStore.setState({ vaultPath: null })
			useTagsStore.setState({ tags: [], tagColors: {} })
			if (state.vault) refreshSoon(FIRST_READ_DELAY_MS)
		}),
		subscribeVaultIndexChanges(() => refreshSoon()),
		noteCache.onDiskContentChange(() => refreshSoon()),
		getPlatform().sync?.onActivity?.((activity) => {
			if (WATCHED_FILES.includes(activity.path) && changesFileHere(activity)) refreshSoon()
		}),
	]
	return () => {
		if (timer) clearTimeout(timer)
		for (const unsubscribe of unsubscribes) unsubscribe?.()
	}
}
