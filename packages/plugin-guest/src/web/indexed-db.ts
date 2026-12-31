import type { HostClient } from "../client"
import { IDBCursor, IDBCursorWithValue } from "./indexed-db/cursor"
import { IDBDatabase, IDBFactory, IDBVersionChangeEvent } from "./indexed-db/database"
import { IDBKeyRange } from "./indexed-db/keys"
import { IDBIndex, IDBObjectStore } from "./indexed-db/object-store"
import {
	DOMStringList,
	IDBOpenDBRequest,
	IDBRequest,
	IDBTransaction,
} from "./indexed-db/transaction"
import type { createTimers } from "./timers"

export function createIndexedDb(client: HostClient, timers: ReturnType<typeof createTimers>) {
	const nextTurn = () =>
		new Promise<void>((resolve) => {
			timers.globals.setTimeout(resolve, 0)
		})
	return {
		indexedDB: new IDBFactory(client, nextTurn),
		DOMStringList,
		IDBCursor,
		IDBCursorWithValue,
		IDBDatabase,
		IDBFactory,
		IDBIndex,
		IDBKeyRange,
		IDBObjectStore,
		IDBOpenDBRequest,
		IDBRequest,
		IDBTransaction,
		IDBVersionChangeEvent,
	}
}
