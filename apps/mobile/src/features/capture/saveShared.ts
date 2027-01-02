import {
	asNoteName,
	bringsNotes,
	fileLink,
	sharedText,
	sharedTitle,
	withShared,
} from "@/features/capture/sharedContent"
import { forgetSharedItem, type SharedItem } from "@/features/capture/sharedItems"
import { canEditNote } from "@/features/note/noteAccess"
import { attachmentDirectory } from "@/features/note/noteImageFiles"
import { getDailyNote, trackNewNote } from "@/features/templates/dailyNote"
import { mutateNote } from "@/notes/mutateNote"
import { noteCache } from "@/notes/noteCache"
import { getPlatform } from "@/platform"
import { addFile, portableName } from "@/platform/imports"
import { getSettings } from "@/platform/settingsState"
import { findDailyNote } from "@/platform/templates"
import { canWriteVaultPath } from "@/stores/accessStore"
import { useVaultStore } from "@/stores/vaultStore"
import { getBaseName, getParentPath, getRelativePath } from "@/utils/paths"

export type SharedPlace = "new-note" | "daily-note"

function openVaultPath(): string {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) throw new Error("Open a vault to save this.")
	return vaultPath
}

export async function writablePlaces(): Promise<SharedPlace[]> {
	const vaultPath = openVaultPath()
	const places: SharedPlace[] = canWriteVaultPath(vaultPath, true) ? ["new-note"] : []
	const daily = await findDailyNote(vaultPath, getSettings().dailyNotes)
	return canEditNote(daily) ? [...places, "daily-note"] : places
}

async function addShared(notePath: string, item: SharedItem, added: string[]): Promise<void> {
	const vaultPath = openVaultPath()
	const folder = attachmentDirectory(notePath, vaultPath)
	const parts = [sharedText(item)].filter(Boolean)
	for (const file of item.files) {
		const path = await addFile(folder, file.name, file.location)
		added.push(path)
		await trackNewNote(path)
		const relative = getRelativePath(getParentPath(notePath), path)
		const address = relative.startsWith(".") ? relative : `./${relative}`
		parts.push(fileLink(file, getBaseName(path), address))
	}
	const shared = parts.join("\n\n")
	await mutateNote(notePath, (content) => withShared(content, shared))
	// From here on the note has it, and its files have to stay.
	added.length = 0
	await noteCache.flush(notePath)
	const saved = await getPlatform().fs.readFile(notePath)
	if (!saved.replace(/\r\n/gu, "\n").includes(shared)) {
		throw new Error("The note did not take this.")
	}
}

async function copyNotes(item: SharedItem, added: string[]): Promise<string> {
	for (const file of item.files) {
		const path = await addFile(openVaultPath(), asNoteName(file.name), file.location)
		added.push(path)
		await trackNewNote(path)
	}
	return added[0]
}

/** Takes away what a failed attempt left, so that trying again does not make a second copy. */
async function takeBack(added: readonly string[]): Promise<void> {
	const { deleteFile } = useVaultStore.getState()
	for (const path of added.toReversed()) {
		await deleteFile(path).catch((error: unknown) =>
			console.warn("[capture] a file of a failed attempt stays in the vault", error),
		)
	}
}

/** Returns the path of the note. The item goes away only when the note is on the disk. */
export async function saveShared(item: SharedItem, place: SharedPlace): Promise<string> {
	const added: string[] = []
	let notePath: string
	try {
		if (place === "daily-note") {
			const daily = await getDailyNote()
			if (!daily) throw new Error("Open a vault to save this.")
			notePath = daily
			await addShared(notePath, item, added)
		} else if (bringsNotes(item)) {
			notePath = await copyNotes(item, added)
		} else {
			const name = portableName(sharedTitle(item))
			notePath = await useVaultStore.getState().createFile(openVaultPath(), name)
			added.push(notePath)
			await addShared(notePath, item, added)
		}
	} catch (error) {
		await takeBack(added)
		throw error
	}
	await forgetSharedItem(item.id).catch((error: unknown) =>
		console.error("[capture] a saved item still waits", error),
	)
	return notePath
}
