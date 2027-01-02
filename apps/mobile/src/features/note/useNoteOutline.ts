import { useEffect, useState } from "react"

import { noteEditors } from "@/features/editor/noteEditors"
import { extractFrontmatterBody } from "@/notes/frontmatter"
import { noteCache } from "@/notes/noteCache"
import { useNoteIndexStore } from "@/notes/noteIndex"
import { extractHeadings, type NoteHeading } from "@/notes/outline"
import { type Backlink, getPlatform } from "@/platform"
import { findUnlinkedMentions } from "@/platform/search"
import { useVaultStore } from "@/stores/vaultStore"
import { joinPath, toVaultRelativePath } from "@/utils/paths"

export interface UnlinkedMentionView {
	sourcePath: string
	title: string
	context: string
}

interface HeadingsState {
	filePath: string | null
	headings: NoteHeading[]
}

export function useNoteHeadings(filePath: string | null): NoteHeading[] {
	const [state, setState] = useState<HeadingsState>({ filePath: null, headings: [] })

	useEffect(() => {
		if (!filePath) return
		let cancelled = false
		const apply = (content: string) => {
			if (!cancelled)
				setState({ filePath, headings: extractHeadings(extractFrontmatterBody(content)) })
		}
		void noteCache.read(filePath).then(apply, () => apply(""))
		const unsubscribe = noteCache.onContentChange(filePath, (_path, content) => apply(content))
		return () => {
			cancelled = true
			unsubscribe()
		}
	}, [filePath])

	return state.filePath === filePath ? state.headings : []
}

interface BacklinksState {
	backlinks: readonly Backlink[]
	filePath: string | null
}

const NO_BACKLINKS: readonly Backlink[] = []

/** `null` until they are known. */
export function useNoteBacklinks(filePath: string | null): readonly Backlink[] | null {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const version = useNoteIndexStore((state) => state.version)
	const [state, setState] = useState<BacklinksState>({ backlinks: NO_BACKLINKS, filePath: null })

	// A new version asks again.
	useEffect(() => {
		if (!filePath || !vaultPath) return
		let canceled = false
		getPlatform()
			.noteIndex.backlinks(vaultPath, filePath)
			.catch((error: unknown) => {
				console.warn("The links to a note were not read", error)
				return NO_BACKLINKS
			})
			.then((backlinks) => {
				if (!canceled) setState({ backlinks, filePath })
			})
		return () => {
			canceled = true
		}
	}, [filePath, vaultPath, version])

	return state.filePath === filePath ? state.backlinks : null
}

const UNLINKED_LIMIT = 20

export function useUnlinkedMentions(
	filePath: string | null,
	backlinks: readonly Backlink[] | null,
): UnlinkedMentionView[] {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const [state, setState] = useState<{ key: string; mentions: UnlinkedMentionView[] } | null>(null)
	const key = `${filePath ?? ""}|${backlinks?.map((backlink) => backlink.path).join("|")}`

	useEffect(() => {
		if (!filePath || !vaultPath || !backlinks) return
		let canceled = false
		const toId = (path: string) => toVaultRelativePath(path, vaultPath) ?? path
		const linked = backlinks.map((backlink) => toId(backlink.path))
		findUnlinkedMentions(vaultPath, toId(filePath), linked, UNLINKED_LIMIT)
			.then((results) => {
				if (canceled) return
				setState({
					key,
					mentions: results.map(({ passages, path, title }) => ({
						sourcePath: joinPath(vaultPath, path),
						title,
						context: passages[0]?.parts.map((part) => part.text).join("") ?? "",
					})),
				})
			})
			.catch((error: unknown) => {
				console.warn("Mentions without a link were not found", error)
				if (!canceled) setState({ key, mentions: [] })
			})
		return () => {
			canceled = true
		}
	}, [backlinks, filePath, key, vaultPath])

	return state?.key === key ? state.mentions : []
}

export function revealHeading(heading: NoteHeading): void {
	noteEditors.run("mobile.reveal-line", heading.line)
}
