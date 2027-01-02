import { refreshDatabases } from "@/features/database/databasesStore"
import { mutateNote } from "@/notes/mutateNote"
import { noteCache } from "@/notes/noteCache"
import {
	addDatabaseRow,
	changeDatabase,
	createDatabaseFolder,
	type DatabaseChange,
	type DatabasePage,
	type DatabaseRow,
	findDetachedDatabase,
	type NewDatabase,
	readRowTemplate,
} from "@/platform/databases"
import { editProperty } from "@/platform/properties"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { getVaultIndex, trackCreatedFiles, useVaultStore } from "@/stores/vaultStore"
import { getBaseName, joinPath } from "@/utils/paths"
import { reportAppError } from "@/utils/reportAppError"

const UNTITLED = "Untitled database"

function openVaultPath(): string {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) throw new Error("No vault is open")
	return vaultPath
}

const notePathOf = (folderPath: string) => joinPath(folderPath, `${getBaseName(folderPath)}.md`)

/** The screens show what is on the disk, so they read it again once the change is there. */
async function settle(path: string): Promise<void> {
	await noteCache.flush(path).catch((error: unknown) => {
		console.warn("[databases] a note is not on the disk yet:", error)
	})
	await refreshDatabases()
}

/** Returns the view that the change added. */
export async function changeDatabaseSettings(
	folderPath: string,
	change: DatabaseChange,
	options?: { allowMissing: boolean },
): Promise<string | null> {
	const notePath = notePathOf(folderPath)
	assertVaultPathWritable(notePath)
	const added: (string | null)[] = []
	await mutateNote(
		notePath,
		(text) => {
			const changed = changeDatabase(text, change)
			added.push(changed.view)
			return changed.text
		},
		options,
	)
	await settle(notePath)
	return added.at(-1) ?? null
}

export async function changeRowStatus(
	row: DatabaseRow,
	{ holdsMany, key }: NonNullable<DatabasePage["status"]>,
	option: string,
): Promise<void> {
	try {
		assertVaultPathWritable(row.path)
		const set = holdsMany ? [option] : option
		await mutateNote(row.path, (text) => editProperty(row.path, text, key, { set }))
		await settle(row.path)
	} catch (cause) {
		await reportAppError({
			cause,
			context: { key, path: row.path },
			operation: "database.change-status",
			source: "databases",
			userMessage: cause instanceof Error ? cause.message : "The value could not be saved.",
		})
	}
}

export async function createRow(
	folderPath: string,
	place: { view: string; group: string | null; template: string | null },
): Promise<string> {
	assertVaultPathWritable(folderPath, true)
	const path = await addDatabaseRow(openVaultPath(), folderPath, place)
	trackCreatedFiles([path])
	await refreshDatabases()
	return path
}

export async function saveRowTemplate(folderPath: string, row: DatabaseRow): Promise<void> {
	await noteCache.flush(row.path)
	const text = await readRowTemplate(openVaultPath(), row.path)
	await changeDatabaseSettings(folderPath, { addTemplate: { name: row.title, text } })
}

/** Returns the folder of the new database. */
export async function createDatabase(database: NewDatabase): Promise<string> {
	const vaultPath = openVaultPath()
	assertVaultPathWritable(database.parentPath, true)
	const made = await createDatabaseFolder(vaultPath, {
		...database,
		name: database.name.trim() || UNTITLED,
	})
	trackCreatedFiles(made.files, [made.folderPath])
	await refreshDatabases()
	return made.folderPath
}

/** Gives a folder the note with the views. Its other notes stay as they are. */
export async function convertFolder(folderPath: string): Promise<void> {
	const notePath = notePathOf(folderPath)
	const isNew = !getVaultIndex().has(notePath)
	const detached = isNew ? await findDetachedDatabase(openVaultPath(), folderPath) : null
	if (detached) {
		await useVaultStore.getState().renameFile(detached, getBaseName(notePath))
		await refreshDatabases()
		return
	}
	await changeDatabaseSettings(folderPath, "start", { allowMissing: true })
	if (isNew) trackCreatedFiles([notePath])
}
