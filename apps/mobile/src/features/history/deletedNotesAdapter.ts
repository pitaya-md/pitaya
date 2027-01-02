import { useEffect, useState, useSyncExternalStore } from "react"

import { dayLabel } from "@/features/history/dayLabel"
import { type DeletedFileInfo, getPlatform } from "@/platform"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { useVaultStore } from "@/stores/vaultStore"
import { getBaseName, getParentPath } from "@/utils/paths"

export interface DeletedNote {
	id: string
	title: string
	folder: string
	deletedAt: number
	version: number
}

export interface DeletedNoteGroup {
	label: string
	notes: DeletedNote[]
}

interface DeletedNotesState {
	notes: DeletedNote[]
	loading: boolean
	error: string | null
}

const listeners = new Set<() => void>()
let state: DeletedNotesState = { notes: [], loading: false, error: null }

function setState(next: Partial<DeletedNotesState>): void {
	state = { ...state, ...next }
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

function getState(): DeletedNotesState {
	return state
}

function isLinked(): boolean {
	return useRemoteVaultStore.getState().linkedVaultId !== null
}

function toDeletedNote(file: DeletedFileInfo): DeletedNote {
	const folder = getParentPath(file.path)
	return {
		id: file.path,
		title: getBaseName(file.path).replace(/\.md$/i, ""),
		folder: folder || (useVaultStore.getState().vault?.name ?? "Vault"),
		deletedAt: file.deletedAt ? Date.parse(file.deletedAt) : 0,
		version: file.version,
	}
}

export async function loadDeletedNotes(): Promise<void> {
	if (!isLinked()) {
		setState({ notes: [], loading: false, error: "Link this vault to see deleted notes." })
		return
	}
	setState({ loading: true, error: null })
	try {
		const files = await getPlatform().sync.listDeletedFiles()
		const notes = files
			.filter((file) => /\.md$/i.test(file.path))
			.map(toDeletedNote)
			.sort((left, right) => right.deletedAt - left.deletedAt)
		setState({ notes, loading: false })
	} catch (error) {
		setState({ loading: false, error: error instanceof Error ? error.message : String(error) })
	}
}

export function useDeletedNotes(): DeletedNotesState {
	useEffect(() => {
		void loadDeletedNotes()
	}, [])
	return useSyncExternalStore(subscribe, getState, getState)
}

export function findDeletedNote(id: string | null): DeletedNote | null {
	return state.notes.find((note) => note.id === id) ?? null
}

export function useDeletedNoteBody(note: DeletedNote | null): string | null {
	const [body, setBody] = useState<{ id: string; text: string } | null>(null)
	useEffect(() => {
		if (!note || !isLinked()) return
		let canceled = false
		void getPlatform()
			.sync.downloadVersion(note.id, note.version)
			.then((text) => {
				if (!canceled) setBody({ id: note.id, text })
			})
			.catch(() => {
				if (!canceled) setBody({ id: note.id, text: "" })
			})
		return () => {
			canceled = true
		}
	}, [note])
	return body && note && body.id === note.id ? body.text : null
}

export function groupDeletedNotes(notes: readonly DeletedNote[]): DeletedNoteGroup[] {
	const now = Date.now()
	const groups: DeletedNoteGroup[] = []
	for (const note of notes) {
		const label = dayLabel(note.deletedAt, now)
		const last = groups.at(-1)
		if (last?.label === label) last.notes.push(note)
		else groups.push({ label, notes: [note] })
	}
	return groups
}

export function deletedMomentLabel(note: DeletedNote): string {
	const label = dayLabel(note.deletedAt).toLowerCase()
	const date = new Date(note.deletedAt)
	const time = date.toLocaleTimeString(undefined, {
		hour: "2-digit",
		hour12: false,
		minute: "2-digit",
	})
	if (label === "earlier") {
		return `${date.toLocaleDateString(undefined, { day: "numeric", month: "short" })} at ${time}`
	}
	return `${label} at ${time}`
}

export async function restoreDeletedNote(note: DeletedNote): Promise<void> {
	if (!isLinked()) throw new Error("Link this vault to restore notes.")
	await getPlatform().sync.restoreDeletedFile(note.id)
	setState({ notes: state.notes.filter((candidate) => candidate.id !== note.id) })
}

export async function copyDeletedNoteText(text: string): Promise<void> {
	await getPlatform().clipboard.writeText(text)
}
