import { getParentPath, useVaultStore } from "@pitaya/core"
import type { PropertyDefinition } from "@pitaya/properties"
import { useEffect, useState } from "react"

import { useDatabases, useDatabasesRound } from "@/features/database/databasesStore"
import { readSharedProperties } from "@/platform/databases"

const NONE: PropertyDefinition[] = []

/** The properties that the notes of the database around this note have in common. */
export function useSharedProperties(filePath: string | null): PropertyDefinition[] {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const database = useDatabases()[filePath ? getParentPath(filePath) : ""]
	const round = useDatabasesRound()
	const [shared, setShared] = useState({ path: "", properties: NONE })
	const rowPath = database && database.notePath !== filePath ? filePath : null

	useEffect(() => {
		if (!vaultPath || !rowPath) return
		let isOld = false
		readSharedProperties(vaultPath, rowPath).then(
			(properties) => {
				if (!isOld) setShared({ path: rowPath, properties })
			},
			(error: unknown) => console.warn(`[databases] no properties in round ${round}:`, error),
		)
		return () => {
			isOld = true
		}
	}, [round, rowPath, vaultPath])

	return rowPath !== null && shared.path === rowPath ? shared.properties : NONE
}
