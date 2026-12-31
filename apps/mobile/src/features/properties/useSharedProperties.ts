import {
	getParentPath,
	retainDatabase,
	selectDatabaseByFolder,
	selectDatabaseRows,
	useDatabaseStore,
} from "@pitaya/core"
import type { PropertyDefinition, VaultSchema } from "@pitaya/properties"
import { isDatabaseRowPath, resolveDatabaseProperties } from "@pitaya/properties/database"
import { useEffect, useMemo } from "react"

const NONE: PropertyDefinition[] = []

/** The properties that the notes of the database around this note have in common. */
export function useSharedProperties(
	filePath: string | null,
	schema: VaultSchema,
): PropertyDefinition[] {
	const folderPath = filePath ? getParentPath(filePath) : ""
	const config = useDatabaseStore(selectDatabaseByFolder(folderPath))?.config ?? null
	const rows = useDatabaseStore(selectDatabaseRows(folderPath))
	const isRow = filePath !== null && config !== null && isDatabaseRowPath(filePath, folderPath)

	useEffect(() => (isRow ? retainDatabase(folderPath) : undefined), [folderPath, isRow])

	return useMemo(
		() => (isRow ? resolveDatabaseProperties(schema, Object.values(rows), config).properties : NONE),
		[config, isRow, rows, schema],
	)
}
