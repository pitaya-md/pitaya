import { getPlatform } from "@pitaya/platform"
import { locateFrontmatter, projectRawNote, type RawNoteProjection } from "@pitaya/properties"
import { keepNoteVersion } from "../history/keepNoteVersion"
import { noteCache } from "../noteCache"
import { useWorkspaceStore } from "../stores/workspaceStore"

export interface NoteDocumentSnapshot {
	filePath: string
	/** The whole note, with its frontmatter. */
	text: string
	/** Grows with each change of `text` from elsewhere. */
	textRevision: number
	body: string
	projection: RawNoteProjection
	revision: number
}

export interface NoteDocumentSessionOptions {
	onChange: (snapshot: NoteDocumentSnapshot) => void
	onError?: (error: unknown) => void
}

const KEPT_BASES = 8

export interface NoteBodyUpdateOptions {
	baseRevision?: number
}

export interface NoteTextUpdate {
	baseRevision: number
	/** Without it the text belongs to others, and only shows here. */
	persist: boolean
	/** Whether this device notes in the file who edited it and when. */
	prepare: boolean
}

export interface NoteDocumentSession {
	readonly filePath: string
	getSnapshot: () => NoteDocumentSnapshot | null
	getRawContent: () => string | null
	updateBody: (body: string, options?: NoteBodyUpdateOptions) => boolean
	/** For a body that `updateBody` refused, because something else had replaced its base. */
	joinBody: (body: string, baseRevision: number) => Promise<boolean>
	updateText: (text: string, update: NoteTextUpdate) => boolean
	/** For a text that `updateText` refused. */
	joinText: (text: string, baseRevision: number) => Promise<boolean>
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
	let frontmatterPrefix = ""
	let snapshot: NoteDocumentSnapshot | null = null
	let tabsMarkedDirty = false
	let joins: Promise<unknown> = Promise.resolve()
	const bases = { body: new Map<number, string>(), text: new Map<number, string>() }

	const keepBase = (part: "body" | "text", revision: number, base: string) => {
		bases[part].set(revision, base)
		bases[part].delete(revision - KEPT_BASES)
	}

	const join = async (
		part: "body" | "text",
		typed: string,
		baseRevision: number,
	): Promise<boolean> => {
		const { fs } = getPlatform()
		while (fs.joinTypedText && !noteCache.hasLiveDocument(filePath)) {
			const current = snapshot
			const base = bases[part].get(baseRevision)
			if (!current || base === undefined) return false
			const merged = await fs.joinTypedText(base, typed, current[part])
			if (snapshot !== current) continue
			if (merged !== current[part]) {
				keepNoteVersion(filePath, current.text, "external")
				noteCache.writeExternal(
					filePath,
					part === "text" ? merged : `${frontmatterPrefix}${merged}`,
				)
			}
			bases[part].set(baseRevision, typed)
			return true
		}
		return false
	}

	const joinInTurn = (part: "body" | "text", typed: string, baseRevision: number) => {
		const joined = joins.then(() => join(part, typed, baseRevision))
		joins = joined.catch(() => undefined)
		return joined
	}

	/** Returns whether the frontmatter is another one. */
	const take = (text: string): boolean => {
		const prefix = getFrontmatterPrefix(text)
		const isSamePrefix = prefix === frontmatterPrefix
		frontmatterPrefix = prefix
		snapshot = {
			revision: 1,
			textRevision: 1,
			...snapshot,
			filePath,
			text,
			body: text.slice(prefix.length),
			projection: snapshot && isSamePrefix ? snapshot.projection : projectRawNote(text),
		}
		return !isSamePrefix
	}

	const applyRawContent = (text: string) => {
		const replaced = snapshot
		if (replaced?.text === text) return
		take(text)
		if (snapshot && replaced) {
			keepBase("text", replaced.textRevision, replaced.text)
			snapshot.textRevision += 1
			if (snapshot.body !== replaced.body) {
				keepBase("body", replaced.revision, replaced.body)
				snapshot.revision += 1
			}
		}
		if (!disposed && snapshot) options.onChange(snapshot)
	}

	const markDirty = () => {
		if (tabsMarkedDirty) return
		tabsMarkedDirty = true
		markFileTabsDirty(filePath)
	}

	const cachedEntry = noteCache.getEntry(filePath)
	if (cachedEntry) {
		applyRawContent(cachedEntry.content)
	} else {
		noteCache
			.readEntry(filePath)
			.then((entry) => {
				if (!disposed && !snapshot) applyRawContent(entry.content)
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
		getRawContent: () => snapshot?.text ?? null,
		updateBody: (body, updateOptions) => {
			if (disposed || !snapshot) return false
			const baseRevision = updateOptions?.baseRevision
			if (baseRevision !== undefined && baseRevision < snapshot.revision) return false
			if (body === snapshot.body) return true
			snapshot = { ...snapshot, body, text: `${frontmatterPrefix}${body}` }
			if (noteCache.hasLiveDocument(filePath)) return true
			noteCache.write(filePath, snapshot.text)
			markDirty()
			return true
		},
		joinBody: (body, baseRevision) => joinInTurn("body", body, baseRevision),
		updateText: (text, { baseRevision, persist, prepare }) => {
			if (disposed || !snapshot) return false
			if (persist && baseRevision < snapshot.textRevision) return false
			if (text === snapshot.text) return true
			const isOtherFrontmatter = take(text)
			noteCache.writeLive(filePath, text, {
				persist,
				prepare,
				notify: isOtherFrontmatter || !prepare,
			})
			if (persist) markDirty()
			if (isOtherFrontmatter) options.onChange(snapshot)
			return true
		},
		joinText: (text, baseRevision) => joinInTurn("text", text, baseRevision),
		dispose: () => {
			disposed = true
			void joins.finally(unsubscribe)
		},
	}
}
