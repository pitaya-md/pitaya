import { getErrorMessage, noteCache, useVaultStore } from "@pitaya/core"
import { getPlatform, type PropertyUse } from "@pitaya/platform"
import {
	createEmptyNotePropertiesSnapshot,
	loadNotePropertiesSnapshot,
	type NotePropertiesSnapshot,
	onVaultSchemaChange,
	type PropertyDefinition,
	projectRawNote,
	removeProperty,
	schemaWithRegisteredProperty,
	schemaWithUpdatedProperty,
	setProperty,
	TAGS_PROPERTY_DEFINITION,
	updateVaultSchema,
} from "@pitaya/properties"
import { useEffect, useState } from "react"

import { toast } from "@/features/feedback/useToast"
import {
	concealProperty,
	revealProperty,
	useRevealedProperties,
} from "@/features/properties/revealedProperties"
import { useSharedProperties } from "@/features/properties/useSharedProperties"

interface ScopedSnapshot {
	filePath: string
	snapshot: NotePropertiesSnapshot
}

const EMPTY_SNAPSHOT = createEmptyNotePropertiesSnapshot()
const EMPTY_USAGE: PropertyUse = { notes: 0, values: {} }

async function runPropertyWrite(task: () => Promise<void>): Promise<boolean> {
	try {
		await task()
		return true
	} catch (error) {
		toast(getErrorMessage(error))
		return false
	}
}

export function useNoteProperties(
	filePath: string | null,
	{ trackUsage = true }: { trackUsage?: boolean } = {},
) {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const [scoped, setScoped] = useState<ScopedSnapshot | null>(null)
	const [usage, setUsage] = useState<Record<string, PropertyUse>>({})
	const revealedKeys = useRevealedProperties(filePath)
	const snapshot = scoped && scoped.filePath === filePath ? scoped.snapshot : EMPTY_SNAPSHOT
	const sharedDefinitions = useSharedProperties(filePath, snapshot.schema)

	useEffect(() => {
		if (!filePath || !vaultPath) return
		const tracker = { disposed: false, latest: 0 }
		const refresh = (rawContent?: string) => {
			tracker.latest += 1
			const generation = tracker.latest
			const options = rawContent === undefined ? {} : { projection: projectRawNote(rawContent) }
			void loadNotePropertiesSnapshot(filePath, options).then(
				(next) => {
					if (!tracker.disposed && generation === tracker.latest) {
						setScoped({ filePath, snapshot: next })
					}
				},
				(error) => toast(getErrorMessage(error)),
			)
		}
		refresh()
		const unsubscribeContent = noteCache.onContentChange(filePath, (_path, content) =>
			refresh(content),
		)
		const unsubscribeSchema = onVaultSchemaChange(vaultPath, () => refresh())
		return () => {
			tracker.disposed = true
			unsubscribeContent()
			unsubscribeSchema()
		}
	}, [filePath, vaultPath])

	useEffect(() => {
		if (!vaultPath || !trackUsage) return
		let cancelled = false
		const keys = snapshot.schema.properties.map((definition) => definition.key)
		getPlatform()
			.noteIndex.propertyUses(vaultPath, keys)
			.then((uses) => {
				if (cancelled) return
				setUsage(Object.fromEntries(keys.map((key, index) => [key, uses[index] ?? EMPTY_USAGE])))
			})
			.catch((error: unknown) => console.warn("The use of the properties was not read", error))
		return () => {
			cancelled = true
		}
	}, [snapshot.schema, trackUsage, vaultPath])

	function findDefinition(key: string | undefined): PropertyDefinition | null {
		if (!key) return null
		return (
			snapshot.schema.properties.find((definition) => definition.key === key) ??
			snapshot.observedDefinitions.find((definition) => definition.key === key) ??
			sharedDefinitions.find((definition) => definition.key === key) ??
			(key === TAGS_PROPERTY_DEFINITION.key ? TAGS_PROPERTY_DEFINITION : null)
		)
	}

	function reveal(key: string) {
		if (filePath) revealProperty(filePath, key)
	}

	async function setValue(definition: PropertyDefinition, value: unknown): Promise<boolean> {
		if (!filePath) return false
		return runPropertyWrite(() => setProperty(filePath, definition.key, value))
	}

	async function removeValue(definition: PropertyDefinition): Promise<boolean> {
		if (!filePath) return false
		concealProperty(filePath, definition.key)
		return runPropertyWrite(() => removeProperty(filePath, definition.key))
	}

	/** Keeps the row on screen, because its value may follow. */
	async function clearValue(definition: PropertyDefinition): Promise<boolean> {
		if (!filePath) return false
		revealProperty(filePath, definition.key)
		return runPropertyWrite(() => removeProperty(filePath, definition.key))
	}

	async function saveDefinition(definition: PropertyDefinition): Promise<boolean> {
		if (!vaultPath) return false
		const exists = snapshot.schema.properties.some((candidate) => candidate.id === definition.id)
		const next = exists
			? schemaWithUpdatedProperty(snapshot.schema, definition)
			: schemaWithRegisteredProperty(snapshot.schema, definition)
		return runPropertyWrite(() => updateVaultSchema(vaultPath, next))
	}

	return {
		clearValue,
		filePath,
		findDefinition,
		persistedMeta: snapshot.persistedMeta,
		removeValue,
		resolvedMeta: snapshot.resolvedMeta,
		reveal,
		revealedKeys,
		saveDefinition,
		schema: snapshot.schema,
		authorConfig: snapshot.authorConfig,
		setValue,
		sharedDefinitions,
		usageFor: (key: string) => usage[key] ?? EMPTY_USAGE,
		vaultPath,
	}
}

export type NoteProperties = ReturnType<typeof useNoteProperties>
