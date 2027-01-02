import type { BookmarkToggleResult } from "@pitaya.md/api"
import { useSyncExternalStore } from "react"

import { toBookmarkPath } from "@/features/bookmarks/bookmarkPaths"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { getPlatform } from "@/platform"
import {
	type Bookmark,
	moveBookmark,
	readBookmarks,
	reorderBookmark as reorder,
	setBookmark as set,
} from "@/platform/bookmarks"
import { useVaultStore } from "@/stores/vaultStore"
import { changesFileHere } from "@/sync/activity"
import { oneAtATime } from "@/utils/oneAtATime"
import { VAULT_FILES } from "@/utils/paths"

interface BookmarksState {
	bookmarks: Bookmark[]
	paths: Record<string, true>
}

const noBookmarks: BookmarksState = { bookmarks: [], paths: {} }
const listeners = new Set<() => void>()
let state = noBookmarks
let lastRequest: Promise<unknown> = Promise.resolve()

function show(bookmarks: Bookmark[]): void {
	if (JSON.stringify(bookmarks) === JSON.stringify(state.bookmarks)) return
	state = {
		bookmarks,
		paths: Object.fromEntries(bookmarks.map(({ path }) => [path, true] as const)),
	}
	for (const listener of listeners) listener()
}

export function subscribeBookmarks(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function getBookmarks(): BookmarksState {
	return state
}

export function useBookmarks(): Bookmark[] {
	return useSyncExternalStore(subscribeBookmarks, getBookmarks, getBookmarks).bookmarks
}

function isPathBookmarked(notePath: string | null): boolean {
	const vaultPath = useVaultStore.getState().vault?.path
	const prefix = vaultPath ? `${vaultPath}/` : null
	if (!notePath || !prefix || !notePath.startsWith(prefix)) return false
	return state.paths[notePath.slice(prefix.length)] === true
}

export function useIsBookmarked(notePath: string | null): boolean {
	const getSnapshot = () => isPathBookmarked(notePath)
	return useSyncExternalStore(subscribeBookmarks, getSnapshot, getSnapshot)
}

/** One request at a time, so that the list on the screen is never an older one. */
function ask(run: (vaultPath: string) => Promise<Bookmark[]>): Promise<void> {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return Promise.reject(new Error("No vault is open"))
	const request = lastRequest
		.catch(() => undefined)
		.then(async () => {
			const bookmarks = await run(vaultPath)
			if (useVaultStore.getState().vault?.path === vaultPath) show(bookmarks)
		})
	lastRequest = request
	return request
}

/** Takes a note of the vault, with or without the path of the vault. */
export async function setBookmark(path: string, isBookmarked: boolean): Promise<Bookmark | null> {
	const bookmark = toBookmarkPath(useVaultStore.getState().vault?.path, path)
	await ask((vaultPath) => set(vaultPath, bookmark, isBookmarked))
	return state.bookmarks.find((item) => item.path === bookmark) ?? null
}

export async function toggleBookmark(path: string, force?: boolean): Promise<BookmarkToggleResult> {
	const isBookmarked = state.paths[toBookmarkPath(useVaultStore.getState().vault?.path, path)]
	const bookmark = await setBookmark(path, force ?? !isBookmarked)
	return { bookmark, bookmarked: bookmark !== null }
}

export function reorderBookmark(bookmark: string, index: number): Promise<void> {
	return ask((vaultPath) => reorder(vaultPath, bookmark, index))
}

/** Points a bookmark to another note. */
export function relinkBookmark(bookmark: string, notePath: string): Promise<void> {
	return ask((vaultPath) =>
		moveBookmark(vaultPath, bookmark, toBookmarkPath(vaultPath, notePath)),
	)
}

export const refreshBookmarks = oneAtATime(async () => {
	if (!useVaultStore.getState().vault) return show([])
	await ask(readBookmarks)
})

function refresh(): void {
	refreshBookmarks().catch((error) =>
		console.warn("[bookmarks] the bookmarks were not read:", error),
	)
}

/** The core keeps the bookmarks of notes that move or go away, so each change of files asks it. */
export function startBookmarks(): () => void {
	refresh()
	const unsubscribes = [
		useVaultStore.subscribe((next, previous) => {
			if (next.vault?.path === previous.vault?.path) return
			show([])
			refresh()
		}),
		useNoteIndexStore.subscribe((next, previous) => {
			if (next.version !== previous.version) refresh()
		}),
		getPlatform().sync.onActivity?.((activity) => {
			if (activity.path === VAULT_FILES.bookmarks && changesFileHere(activity)) refresh()
		}),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe?.()
	}
}
