import { bounds, concat, encodeKey, type KeyPath } from "./keys"

export interface IndexSchema {
	id: number
	keyPath: Exclude<KeyPath, null>
	unique: boolean
	multiEntry: boolean
}

export interface StoreSchema {
	id: number
	keyPath: KeyPath
	autoIncrement: boolean
	indexes: Record<string, IndexSchema>
}

export interface DatabaseSchema {
	version: number
	nextId: number
	stores: Record<string, StoreSchema>
}

const Space = { schema: 1, content: 2 } as const
const Part = { generator: 0, records: 1, index: 2 } as const

function number(value: number): Uint8Array {
	const bytes = new Uint8Array(4)
	new DataView(bytes.buffer).setUint32(0, value)
	return bytes
}

/** Where each part of a database is in the plugin's store. */
export const places = {
	schemas: () => bounds(null, Uint8Array.of(Space.schema)),
	schema: (database: string) => concat(Uint8Array.of(Space.schema), encodeKey(database)),
	content: (database: string) => concat(Uint8Array.of(Space.content), encodeKey(database)),
	store: (database: string, store: StoreSchema) =>
		concat(places.content(database), number(store.id)),
	generator: (store: Uint8Array) => concat(store, Uint8Array.of(Part.generator)),
	records: (store: Uint8Array) => concat(store, Uint8Array.of(Part.records)),
	index: (store: Uint8Array, index: IndexSchema) =>
		concat(store, Uint8Array.of(Part.index), number(index.id)),
}

export function writeJson(value: unknown): Uint8Array {
	return new TextEncoder().encode(JSON.stringify(value))
}

export function readJson<Value>(bytes: ArrayBuffer): Value {
	return JSON.parse(new TextDecoder().decode(bytes)) as Value
}
