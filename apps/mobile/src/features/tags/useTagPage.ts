import { useEffect, useMemo, useState } from "react"

import { useNoteIndexStore } from "@/notes/noteIndex"
import { getPlatform, type TaggedNote, type VaultTag } from "@/platform"
import { useTagsStore } from "@/stores/tagsStore"
import { useVaultStore } from "@/stores/vaultStore"
import { useVaultModifiedTimes } from "@/vault/vaultIndexHooks"

const RECENT_WINDOW_MS = 14 * 24 * 60 * 60 * 1000

export interface TagPageNote {
	filePath: string
	modifiedAt: number | null
	tags: string[]
}

export interface TagPage {
	childTags: VaultTag[]
	older: TagPageNote[]
	ready: boolean
	recent: TagPageNote[]
}

interface FoundNotes {
	notes: TaggedNote[]
	readAt: number
	tag: string
	vaultPath: string
}

/** The notes with a tag or one below it, and only those of `childTag` when there is one. */
export function useTagPage(tag: string, childTag: string | null): TagPage {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const version = useNoteIndexStore((state) => state.version)
	const tags = useTagsStore((state) => state.tags)
	const modifiedTimes = useVaultModifiedTimes()
	const [found, setFound] = useState<FoundNotes | null>(null)
	const key = tag.toLowerCase()
	const shown = (childTag ?? tag).toLowerCase()

	// A new version asks again.
	useEffect(() => {
		if (!vaultPath) return
		let canceled = false
		getPlatform()
			.noteIndex.taggedNotes(vaultPath, shown)
			.then((notes) => {
				if (!canceled) setFound({ notes, readAt: Date.now(), tag: shown, vaultPath })
			})
			.catch((error: unknown) => console.warn("The notes of a tag were not read", error))
		return () => {
			canceled = true
		}
	}, [shown, vaultPath, version])

	return useMemo(() => {
		const ready = found !== null && found.tag === shown && found.vaultPath === vaultPath
		const recentFrom = (found?.readAt ?? 0) - RECENT_WINDOW_MS
		const notes = (ready ? found.notes : [])
			.map((note) => ({
				filePath: note.path,
				modifiedAt: modifiedTimes.get(note.path) ?? null,
				tags: note.tags.filter((other) => other !== key),
			}))
			.sort((a, b) => (b.modifiedAt ?? 0) - (a.modifiedAt ?? 0))
		const isRecent = (note: TagPageNote) => (note.modifiedAt ?? 0) >= recentFrom
		return {
			childTags: tags.filter(
				(other) =>
					other.tag.startsWith(`${key}/`) && !other.tag.slice(key.length + 1).includes("/"),
			),
			older: notes.filter((note) => !isRecent(note)),
			ready,
			recent: notes.filter(isRecent),
		}
	}, [found, key, modifiedTimes, shown, tags, vaultPath])
}
