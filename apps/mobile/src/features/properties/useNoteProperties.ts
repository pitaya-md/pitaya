import { useEffect, useEffectEvent, useState } from "react"

import {
	refreshDatabases,
	useDatabases,
	useDatabasesRound,
} from "@/features/database/databasesStore"
import { toast } from "@/features/feedback/useToast"
import {
	concealProperty,
	revealProperty,
	useRevealedProperties,
} from "@/features/properties/revealedProperties"
import { mutateNote } from "@/notes/mutateNote"
import { noteCache } from "@/notes/noteCache"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { getPlatform, type NoteSyncMetadata, type PropertyUse } from "@/platform"
import {
	changeProperty,
	defineProperty,
	type DefinitionChange,
	editProperty,
	type NoteProperties as PropertiesOfNote,
	type NoteProperty,
	type PropertyEdit,
	readNoteProperties,
	readSharedProperties,
	type SharedProperty,
} from "@/platform/properties"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { useVaultStore } from "@/stores/vaultStore"
import { getParentPath, toVaultRelativePath } from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"

const NOTHING: PropertiesOfNote = { automatic: [], icon: null, others: [], shown: [] }
const NOT_SHARED: SharedProperty[] = []
const UNUSED: PropertyUse = { notes: 0, values: {} }

/** The properties that the notes of the database around this note have in common. */
function useSharedProperties(filePath: string | null): SharedProperty[] {
	const database = useDatabases()[filePath ? getParentPath(filePath) : ""]
	const round = useDatabasesRound()
	const [read, setRead] = useState({ path: "", shared: NOT_SHARED })
	const rowPath = database && database.notePath !== filePath ? filePath : null

	useEffect(() => {
		if (!rowPath) return
		let isOld = false
		readSharedProperties(rowPath).then(
			(shared) => {
				if (isOld) return
				setRead((last) => {
					const isSame =
						last.path === rowPath && JSON.stringify(last.shared) === JSON.stringify(shared)
					return isSame ? last : { path: rowPath, shared }
				})
			},
			(error: unknown) => console.warn(`[properties] not shared in round ${round}:`, error),
		)
		return () => {
			isOld = true
		}
	}, [round, rowPath])

	return rowPath !== null && read.path === rowPath ? read.shared : NOT_SHARED
}

/** Who made a note and who changed it last, which only the server knows. */
function useOrigin(filePath: string | null, isAsked: boolean): NoteSyncMetadata | null {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const [read, setRead] = useState<{ path: string; origin: NoteSyncMetadata | null } | null>(null)
	const relativePath = filePath && vaultPath ? toVaultRelativePath(filePath, vaultPath) : null

	useEffect(() => {
		if (!relativePath || !isAsked) return
		let isOld = false
		getPlatform()
			.sync.getNoteMetadata(relativePath)
			.then(
				(origin) => {
					if (!isOld) setRead({ origin, path: relativePath })
				},
				(error: unknown) => console.warn("[properties] the server did not tell:", error),
			)
		return () => {
			isOld = true
		}
	}, [isAsked, relativePath])

	return read !== null && read.path === relativePath ? read.origin : null
}

async function readText(filePath: string): Promise<string> {
	return noteCache.getEntry(filePath)?.content ?? (await getPlatform().fs.readFile(filePath))
}

/** Returns what went wrong, or `null`. */
async function attempt(task: () => Promise<unknown>): Promise<string | null> {
	try {
		await task()
		return null
	} catch (error) {
		return getErrorMessage(error)
	}
}

export function useNoteProperties(
	filePath: string | null,
	{ trackUsage = true }: { trackUsage?: boolean } = {},
) {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const [read, setRead] = useState<{ path: string; properties: PropertiesOfNote } | null>(null)
	const [usage, setUsage] = useState<Record<string, PropertyUse>>({})
	const indexVersion = useNoteIndexStore((state) => state.version)
	const round = useDatabasesRound()
	const revealedKeys = useRevealedProperties(filePath)
	const shared = useSharedProperties(filePath)
	const { automatic, icon, others, shown } =
		read !== null && read.path === filePath ? read.properties : NOTHING
	const origin = useOrigin(filePath, trackUsage && automatic.length > 0)
	const all = [...shown, ...automatic, ...others]
	const keys = JSON.stringify(all.map(({ key }) => key))

	const refresh = useEffectEvent(async (path: string, isOld: () => boolean, content?: string) => {
		try {
			const context = { origin, revealed: [...revealedKeys], shared }
			const text = content ?? (await readText(path))
			const properties = await readNoteProperties(path, text, context)
			if (!isOld()) setRead({ path, properties })
		} catch (error) {
			if (!isOld()) console.warn("[properties] they were not read:", error)
		}
	})

	useEffect(() => {
		if (!filePath) return
		let latest = 0
		const ask = (content?: string) => {
			latest += 1
			const own = latest
			void refresh(filePath, () => own !== latest, content)
		}
		ask()
		const unsubscribe = noteCache.onContentChange(filePath, (_path, content) => ask(content))
		return () => {
			latest += 1
			unsubscribe()
		}
	}, [filePath, origin, revealedKeys, round, shared])

	useEffect(() => {
		if (!vaultPath || !trackUsage) return
		let isOld = false
		const asked: string[] = JSON.parse(keys)
		getPlatform()
			.noteIndex.propertyUses(vaultPath, asked)
			.then((uses) => {
				if (isOld) return
				setUsage(Object.fromEntries(asked.map((key, index) => [key, uses[index] ?? UNUSED])))
			})
			.catch((error: unknown) => 
				console.warn(`[properties] their use was not read at ${indexVersion}:`, error),
			)
		return () => {
			isOld = true
		}
	}, [indexVersion, keys, trackUsage, vaultPath])

	async function write(key: string, edit: PropertyEdit): Promise<string | null> {
		if (!filePath) return null
		return attempt(async () => {
			assertVaultPathWritable(filePath)
			await mutateNote(filePath, (text) => editProperty(filePath, text, key, edit))
		})
	}

	async function tell(problem: Promise<string | null>): Promise<boolean> {
		const message = await problem
		if (message) toast(message)
		return message === null
	}

	function reveal(key: string) {
		if (filePath) revealProperty(filePath, key)
	}

	return {
		automatic,
		/** Returns the id of a new option. `undefined` when it failed. */
		async change(
			property: NoteProperty,
			change: DefinitionChange,
		): Promise<string | null | undefined> {
			if (!vaultPath) return undefined
			let added: string | null = null
			const isChanged = await tell(
				attempt(async () => {
					added = await changeProperty(vaultPath, property, change)
					await refreshDatabases()
				}),
			)
			return isChanged ? added : undefined
		},
		/** Keeps the row on screen, because its value may follow. */
		async clear({ key }: NoteProperty): Promise<boolean> {
			reveal(key)
			return tell(write(key, { set: null }))
		},
		/** Returns the key of the new property. */
		async define(name: string, kind: string): Promise<string | null> {
			if (!vaultPath) return null
			let key: string | null = null
			await tell(
				attempt(async () => {
					key = await defineProperty(vaultPath, name, kind)
					reveal(key)
					await refreshDatabases()
				}),
			)
			return key
		},
		edit: ({ key }: NoteProperty, edit: PropertyEdit) => tell(write(key, edit)),
		filePath,
		icon,
		find: (key: string | undefined) => all.find((property) => property.key === key) ?? null,
		others,
		async remove({ key }: NoteProperty): Promise<boolean> {
			if (filePath) concealProperty(filePath, key)
			return tell(write(key, { set: null }))
		},
		reveal,
		revealedKeys,
		shown,
		/** Returns what is wrong with the text. An empty one clears the value. */
		async type({ key }: NoteProperty, draft: string): Promise<string | null> {
			if (draft.trim() === "") reveal(key)
			return write(key, { draft })
		},
		usageFor: (key: string) => usage[key] ?? UNUSED,
	}
}

export type NoteProperties = ReturnType<typeof useNoteProperties>
