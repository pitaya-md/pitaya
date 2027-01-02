import { useSyncExternalStore } from "react"

import { type DatabaseFolder, readDatabases } from "@/platform/databases"
import { setDatabaseViewNotes, useVaultStore } from "@/stores/vaultStore"
import { oneAtATime } from "@/utils/oneAtATime"

type Databases = Readonly<Record<string, DatabaseFolder>>

interface VaultDatabases {
	/** By the path of their folder. */
	databases: Databases
	/** Another one each time the notes on the disk may be others. */
	round: number
}

const none: Databases = {}
const listeners = new Set<() => void>()
let current: VaultDatabases = { databases: none, round: 0 }

function show(databases: Databases): void {
	const isSame = JSON.stringify(databases) === JSON.stringify(current.databases)
	current = { databases: isSame ? current.databases : databases, round: current.round + 1 }
	if (!isSame) setDatabaseViewNotes(Object.values(databases).map(({ notePath }) => notePath))
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function getDatabases(): Databases {
	return current.databases
}

export function useDatabases(): Databases {
	return useSyncExternalStore(subscribe, getDatabases, getDatabases)
}

const getRound = () => current.round

export function useDatabasesRound(): number {
	return useSyncExternalStore(subscribe, getRound, getRound)
}

const readAll = oneAtATime(async () => {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) return
	const databases = await readDatabases(vaultPath)
	if (useVaultStore.getState().vault?.path !== vaultPath) return
	show(Object.fromEntries(databases.map((database) => [database.folderPath, database])))
})

/** Reads the databases that the vault has on the disk now. */
export function refreshDatabases(): Promise<void> {
	return readAll().catch((error) => console.warn("[databases] they were not read:", error))
}

export function forgetDatabases(): void {
	show(none)
}
