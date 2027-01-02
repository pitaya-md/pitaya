import { useSyncExternalStore } from "react"

import { PitayaNative } from "../../../modules/pitaya-native"

export interface SharedFile {
	name: string
	type: string
	/** Where it waits on the disk, outside of any vault. */
	location: string
}

/** What a person shared from another app. It stays on the disk until a note has it. */
export interface SharedItem {
	id: string
	text: string
	title: string
	files: SharedFile[]
}

interface StoredItem {
	id: string
	folder: string
	text: string
	title: string
	files: { name: string; type: string; file: string }[]
}

interface SharedItemsState {
	/** The oldest first. */
	items: SharedItem[]
	/** The item that just came from another app, where the person wants to go back to. */
	arrivedId: string | null
	/** Whether the person is being asked about one. */
	isShown: boolean
}

const listeners = new Set<() => void>()
let state: SharedItemsState = { arrivedId: null, isShown: false, items: [] }

function setState(next: Partial<SharedItemsState>): void {
	state = { ...state, ...next }
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function getSharedItems(): SharedItemsState {
	return state
}

export function useSharedItems<T>(select: (state: SharedItemsState) => T): T {
	return useSyncExternalStore(
		subscribe,
		() => select(state),
		() => select(state),
	)
}

/** While the sheet is on the screen. What came is no longer new once it goes away. */
export function showSharedItems(): () => void {
	setState({ isShown: true })
	return () => setState({ arrivedId: null, isShown: false })
}

/** The one that just came goes before those that wait. */
export function nextSharedItem({ arrivedId, items }: SharedItemsState): SharedItem | undefined {
	return items.find((item) => item.id === arrivedId) ?? items[0]
}

async function readItems(): Promise<SharedItem[]> {
	const stored: StoredItem[] = JSON.parse((await PitayaNative?.sharedItems?.()) ?? "[]")
	return stored.map(({ files, folder, id, text, title }) => ({
		files: files.map(({ file, name, type }) => ({ location: `${folder}/${file}`, name, type })),
		id,
		text,
		title,
	}))
}

async function showStored(hasNew: boolean): Promise<void> {
	try {
		const items = await readItems()
		setState({ arrivedId: hasNew ? (items.at(-1)?.id ?? null) : state.arrivedId, items })
	} catch (error) {
		console.error("[capture] the shared items were not read", error)
	}
}

export function refreshSharedItems(): Promise<void> {
	return showStored(false)
}

export function sharedItemArrived(): void {
	void showStored(true)
}

/** After the questions of the first start, nobody expects to land in the other app again. */
export function stayInApp(): void {
	if (state.arrivedId !== null) setState({ arrivedId: null })
}

/** Only for an item that a note has, or that the person does not want. */
export async function forgetSharedItem(id: string): Promise<void> {
	await PitayaNative?.forgetSharedItem?.(id)
	setState({
		arrivedId: state.arrivedId === id ? null : state.arrivedId,
		items: state.items.filter((item) => item.id !== id),
	})
}
