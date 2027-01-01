import { askVault, toCorePath } from "./coreVaults"

/** A note that the person wants at hand. The path is relative to the vault. */
export interface Bookmark {
	path: string
	addedAt: number
}

export async function readBookmarks(vaultPath: string): Promise<Bookmark[]> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(await askVault(vault, (core, location) => core.bookmarks(location)))
}

export async function setBookmark(
	vaultPath: string,
	path: string,
	isBookmarked: boolean,
): Promise<Bookmark[]> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(
		await askVault(vault, (core, location) => core.setBookmark(location, path, isBookmarked)),
	)
}

/** The bookmark of `from` shows `to` and keeps its place. */
export async function moveBookmark(
	vaultPath: string,
	from: string,
	to: string,
): Promise<Bookmark[]> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(await askVault(vault, (core, location) => core.moveBookmark(location, from, to)))
}

export async function reorderBookmark(
	vaultPath: string,
	path: string,
	index: number,
): Promise<Bookmark[]> {
	const vault = await toCorePath(vaultPath)
	return JSON.parse(
		await askVault(vault, (core, location) => core.reorderBookmark(location, path, index)),
	)
}
