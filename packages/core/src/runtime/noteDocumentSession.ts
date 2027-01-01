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
	projection: RawNoteProjection
}

export interface NoteDocumentSessionOptions {
	onChange: (snapshot: NoteDocumentSnapshot) => void
	onError?: (error: unknown) => void
}

const KEPT_BASES = 8

export interface NoteTextUpdate {
	baseRevision: number
	/** Without it the text belongs to others, and only shows here. */
	persist: boolean
	/** Whether this device notes in the file who edited it and when. */
	prepare: boolean
}

export interface NoteDocumentSession {
	/** Changes when the note gets another path. */
	readonly filePath: string
	getSnapshot: () => NoteDocumentSnapshot | null
	getRawContent: () => string | null
	updateText: (text: string, update: NoteTextUpdate) => boolean
	/** For a text that `updateText` refused, because something else had replaced its base. */
	joinText: (text: string, baseRevision: number) => Promise<boolean>
	/** Takes what another session of the note wrote. */
	catchUp: () => void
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
	const bases = new Map<number, string>()

	const join = async (typed: string, baseRevision: number): Promise<boolean> => {
		const { fs } = getPlatform()
		while (fs.joinTypedText) {
			const current = snapshot
			const base = bases.get(baseRevision)
			if (!current || base === undefined) return false
			const merged = await fs.joinTypedText(base, typed, current.text)
			if (snapshot !== current) continue
			if (merged !== current.text) {
				keepNoteVersion(filePath, current.text, "external")
				noteCache.writeExternal(filePath, merged)
			}
			bases.set(baseRevision, typed)
			return true
		}
		return false
	}

	/** Returns whether the frontmatter is another one. */
	const take = (text: string): boolean => {
		const prefix = getFrontmatterPrefix(text)
		const isSamePrefix = prefix === frontmatterPrefix
		frontmatterPrefix = prefix
		snapshot = {
			textRevision: 1,
			...snapshot,
			filePath,
			text,
			projection: snapshot && isSamePrefix ? snapshot.projection : projectRawNote(text),
		}
		return !isSamePrefix
	}

	const applyRawContent = (text: string) => {
		const replaced = snapshot
		if (replaced?.text === text) return
		take(text)
		if (snapshot && replaced) {
			bases.set(replaced.textRevision, replaced.text)
			bases.delete(replaced.textRevision - KEPT_BASES)
			snapshot.textRevision += 1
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

	const stopFollowing = noteCache.onPathChange((oldPath, newPath) => {
		if (oldPath !== filePath || !newPath) return
		filePath = newPath
		if (snapshot) snapshot = { ...snapshot, filePath }
	})

	return {
		get filePath() {
			return filePath
		},
		getSnapshot: () => snapshot,
		getRawContent: () => snapshot?.text ?? null,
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
		joinText: (text, baseRevision) => {
			const joined = joins.then(() => join(text, baseRevision))
			joins = joined.catch(() => undefined)
			return joined
		},
		catchUp: () => {
			const entry = noteCache.getEntry(filePath)
			if (entry) applyRawContent(entry.content)
		},
		dispose: () => {
			disposed = true
			void joins.finally(() => {
				unsubscribe()
				stopFollowing()
			})
		},
	}
}
