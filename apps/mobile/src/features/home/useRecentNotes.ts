import { useVaultStore } from "@pitaya/core"
import type { FileEntry } from "@pitaya/platform"
import { getBaseName } from "@pitaya/platform/utils"
import { useIsFocused } from "expo-router/react-navigation"
import { useEffect, useMemo, useRef, useState } from "react"

import { RECENT_NOTES_READ, selectRecentNotes } from "@/features/home/homeModel"
import { readRecentNotes } from "@/platform/recentNotes"

export interface RecentNote {
	entry: FileEntry
	/** Missing where the row has to read the note itself. */
	firstLine?: string
}

interface CoreNotes {
	/** `null` where the core cannot read the vault. */
	notes: RecentNote[] | null
	vaultPath: string
}

const REREAD_DELAY = 250

async function readFromCore(vaultPath: string): Promise<RecentNote[] | null> {
	try {
		const notes = await readRecentNotes(vaultPath, RECENT_NOTES_READ)
		return (
			notes?.map(({ firstLine, modified, path }) => ({
				entry: { isDir: false, mtime: modified / 1000, name: getBaseName(path), path },
				firstLine,
			})) ?? null
		)
	} catch (error) {
		console.error("[Pitaya Mobile] the core could not read the recent notes", error)
		return null
	}
}

/** The notes that changed last, from the core. `files` stands in until it answers or if it cannot. */
export function useRecentNotes(vaultPath: string, files: readonly FileEntry[]): RecentNote[] {
	const [fromCore, setFromCore] = useState<CoreNotes | null>(null)
	const notes = fromCore?.vaultPath === vaultPath ? fromCore.notes : null
	const lastReadVault = useRef<string | null>(null)
	const focused = useIsFocused()
	const entryVersion = useVaultStore((state) => (focused ? state.fileEntryVersion : null))

	// Every save changes the version, so the core reads again only while the list is on the screen.
	useEffect(() => {
		if (!vaultPath || entryVersion === null) return
		let cancelled = false
		const timer = setTimeout(
			() => {
				void readFromCore(vaultPath).then((read) => {
					if (cancelled) return
					lastReadVault.current = vaultPath
					setFromCore({ notes: read, vaultPath })
				})
			},
			lastReadVault.current === vaultPath ? REREAD_DELAY : 0,
		)
		return () => {
			cancelled = true
			clearTimeout(timer)
		}
	}, [entryVersion, vaultPath])

	return useMemo(
		() => notes ?? selectRecentNotes(files, vaultPath).map((entry) => ({ entry })),
		[files, notes, vaultPath],
	)
}
