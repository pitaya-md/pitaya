import { locateFrontmatter, projectRawNote, type RawNoteProjection } from "@pitaya/properties"
import { captureLocalVersion } from "../history/localHistory"
import { noteCache } from "../noteCache"
import { useWorkspaceStore } from "../stores/workspaceStore"

export interface NoteDocumentSnapshot {
	filePath: string
	body: string
	projection: RawNoteProjection
	revision: number
}

export interface NoteDocumentSessionOptions {
	onChange: (snapshot: NoteDocumentSnapshot) => void
	onError?: (error: unknown) => void
	/** Makes one body of what a person typed over `base` and what something else made of it. */
	mergeBodies?: (base: string, typed: string, current: string) => Promise<string>
}

const REPLACED_BODIES = 8

export interface NoteBodyUpdateOptions {
	baseRevision?: number
}

export interface NoteDocumentSession {
	readonly filePath: string
	getSnapshot: () => NoteDocumentSnapshot | null
	getRawContent: () => string | null
	updateBody: (body: string, options?: NoteBodyUpdateOptions) => boolean
	/** For a body that `updateBody` refused, because something else had replaced its base. */
	joinBody: (body: string, baseRevision: number) => Promise<boolean>
	dispose: () => void
}

function getFrontmatterPrefix(rawContent: string): string {
	const location = locateFrontmatter(rawContent)
	return location ? rawContent.slice(0, location.to) : ""
}

function markFileTabsDirty(filePath: string): void {
	const workspace = useWorkspaceStore.getState()
	for (const pane of Object.values(workspace.panes)) {
		for (const tab of pane.tabs) {
			if (tab.tabType === "file" && tab.filePath === filePath && !tab.isDirty) {
				workspace.markTabDirty(tab.id, true)
			}
		}
	}
}

export function openNoteDocumentSession(
	filePath: string,
	options: NoteDocumentSessionOptions,
): NoteDocumentSession {
	let disposed = false
	let rawContent: string | null = null
	let frontmatterPrefix = ""
	let snapshot: NoteDocumentSnapshot | null = null
	let tabsMarkedDirty = false
	let joins: Promise<unknown> = Promise.resolve()
	const replacedBodies = new Map<number, string>()

	const join = async (typed: string, baseRevision: number): Promise<boolean> => {
		while (options.mergeBodies && !noteCache.hasLiveDocument(filePath)) {
			const current = snapshot
			const replaced = rawContent
			const base = replacedBodies.get(baseRevision)
			if (!current || replaced === null || base === undefined) return false
			const merged = await options.mergeBodies(base, typed, current.body)
			if (snapshot !== current || rawContent !== replaced) continue
			replacedBodies.set(baseRevision, typed)
			if (merged === current.body) return true
			void captureLocalVersion(filePath, replaced, "external")
			noteCache.writeExternal(filePath, `${frontmatterPrefix}${merged}`)
			return true
		}
		return false
	}

	const applyRawContent = (nextRawContent: string) => {
		if (rawContent === nextRawContent) return
		const nextPrefix = getFrontmatterPrefix(nextRawContent)
		const body = nextRawContent.slice(nextPrefix.length)
		const projection =
			snapshot && nextPrefix === frontmatterPrefix
				? snapshot.projection
				: projectRawNote(nextRawContent)
		const revision = snapshot ? snapshot.revision + (body === snapshot.body ? 0 : 1) : 1
		if (snapshot && revision !== snapshot.revision) {
			replacedBodies.set(snapshot.revision, snapshot.body)
			replacedBodies.delete(snapshot.revision - REPLACED_BODIES)
		}
		rawContent = nextRawContent
		frontmatterPrefix = nextPrefix
		snapshot = { filePath, body, projection, revision }
		if (!disposed) options.onChange(snapshot)
	}

	const cachedEntry = noteCache.getEntry(filePath)
	if (cachedEntry) {
		applyRawContent(cachedEntry.content)
	} else {
		noteCache
			.readEntry(filePath)
			.then((entry) => {
				if (!disposed && rawContent === null) applyRawContent(entry.content)
			})
			.catch((error) => {
				if (!disposed) options.onError?.(error)
			})
	}

	const unsubscribe = noteCache.onContentChange(filePath, (_path, content) => {
		applyRawContent(content)
	})

	return {
		filePath,
		getSnapshot: () => snapshot,
		getRawContent: () => rawContent,
		updateBody: (body, updateOptions) => {
			if (disposed || rawContent === null || !snapshot) return false
			const baseRevision = updateOptions?.baseRevision
			if (baseRevision !== undefined && baseRevision < snapshot.revision) return false
			if (body === snapshot.body) return true
			rawContent = `${frontmatterPrefix}${body}`
			snapshot = { ...snapshot, body }
			if (noteCache.hasLiveDocument(filePath)) return true
			noteCache.write(filePath, rawContent)
			if (!tabsMarkedDirty) {
				tabsMarkedDirty = true
				markFileTabsDirty(filePath)
			}
			return true
		},
		joinBody: (body, baseRevision) => {
			const joined = joins.then(() => join(body, baseRevision))
			joins = joined.catch(() => undefined)
			return joined
		},
		dispose: () => {
			disposed = true
			void joins.finally(unsubscribe)
		},
	}
}
