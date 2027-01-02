import { useDeferredValue, useEffect, useState } from "react"

import { changeDatabaseSettings, createRow } from "@/features/database/databaseActions"
import { useDatabasesRound } from "@/features/database/databasesStore"
import { toast } from "@/features/feedback/useToast"
import {
	type DatabaseChange,
	type DatabaseFilter,
	type DatabasePage,
	type DatabaseSort,
	type DatabaseViewKind,
	readDatabasePage,
} from "@/platform/databases"
import { useVaultStore } from "@/stores/vaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

function nextSort(current: DatabaseSort | null, key: string): DatabaseSort | null {
	if (current?.key !== key) return { isDescending: false, key }
	return current.isDescending ? null : { isDescending: true, key }
}

/** An empty list of columns shows all of them, also those that come later. */
function toggleColumn(page: DatabasePage, key: string, isShown: boolean): string[] {
	const shown = new Set(page.columns.map((column) => column.key))
	if (isShown) shown.add(key)
	else shown.delete(key)
	return page.properties.map((property) => property.key).filter((item) => shown.has(item))
}

/** `page` is `undefined` until it was read, and `null` when the folder is not a database. */
export function useDatabase(folderPath: string, requestedView?: string, search = "") {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const round = useDatabasesRound()
	const [viewId, setViewId] = useState(requestedView ?? null)
	const [page, setPage] = useState<DatabasePage | null>()
	const words = useDeferredValue(search)

	useEffect(() => {
		if (!vaultPath) return
		let isOld = false
		readDatabasePage(vaultPath, folderPath, viewId, words).then(
			(next) => {
				if (!isOld) setPage(next)
			},
			(error: unknown) => {
				console.warn(`[databases] not read after round ${round}:`, error)
				if (!isOld) toast(getErrorMessage(error))
			},
		)
		return () => {
			isOld = true
		}
	}, [folderPath, round, vaultPath, viewId, words])

	const view = page?.view.id ?? ""

	function change(what: DatabaseChange): void {
		changeDatabaseSettings(folderPath, what).then(
			(added) => {
				if (added) setViewId(added)
			},
			(error: unknown) => toast(getErrorMessage(error)),
		)
	}

	return {
		addView: (kind: DatabaseViewKind) => change({ addView: { from: view, kind } }),
		cycleSort: (key: string) =>
			change({ sort: { sort: nextSort(page?.sort ?? null, key), view } }),
		duplicateView: () => change({ duplicateView: { view } }),
		folderPath,
		page,
		removeView: () => change({ removeView: { view } }),
		renameView: (name: string) => change({ renameView: { name, view } }),
		selectView: (id: string) => setViewId(id),
		setColumn: (key: string, isShown: boolean) => {
			if (page) change({ columns: { keys: toggleColumn(page, key, isShown), view } })
		},
		setFilter: ({ filter }: DatabaseFilter, isOn: boolean) =>
			change({ filter: { filter, isOn, view } }),
		setGroup: (key: string | null) => change({ group: { key, view } }),
		setSort: (sort: DatabaseSort | null) => change({ sort: { sort, view } }),
		/** Returns the path of the new note. */
		createRow: async (group: string | null, template: string | null): Promise<string | null> => {
			try {
				return await createRow(folderPath, { group, template, view })
			} catch (error) {
				toast(getErrorMessage(error))
				return null
			}
		},
	}
}

export type Database = ReturnType<typeof useDatabase>

/** What the parts of the screen get, which only show once there is a page. */
export type OpenDatabase = Database & { page: DatabasePage }
