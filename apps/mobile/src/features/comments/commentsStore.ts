import { useEffect, useSyncExternalStore } from "react"

import { listNotePeople } from "@/features/collab/collabAdapter"
import { toast } from "@/features/feedback/useToast"
import {
	type CommentThread,
	readComments,
	replyToComment as reply,
	resolveComment as resolve,
} from "@/platform/comments"
import { useAuthStore } from "@/stores/authStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

const noThreads: CommentThread[] = []
const listeners = new Set<() => void>()
/** The comments of the notes on the screen, with how many places show them. */
const shown = new Map<string, { threads: CommentThread[]; places: number }>()

function show(notePath: string, threads: CommentThread[]): void {
	const entry = shown.get(notePath)
	if (!entry) return
	shown.set(notePath, { ...entry, threads })
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

/** The account, in a vault that it syncs. */
export function getCommentAuthor(): string | null {
	const { remoteVaultId } = useRemoteVaultStore.getState().syncConfig
	return remoteVaultId ? (useAuthStore.getState().user?.userId ?? null) : null
}

/** Reads the comments of a note again, if it is on the screen. */
export async function refreshComments(notePath: string): Promise<void> {
	if (shown.has(notePath)) show(notePath, await readComments(notePath))
}

export function useComments(notePath: string | null): CommentThread[] {
	useEffect(() => {
		if (!notePath) return
		const entry = shown.get(notePath)
		shown.set(notePath, { places: (entry?.places ?? 0) + 1, threads: entry?.threads ?? noThreads })
		refreshComments(notePath).catch((error) => toast(getErrorMessage(error)))
		return () => {
			const last = shown.get(notePath)
			if (!last) return
			if (last.places > 1) shown.set(notePath, { ...last, places: last.places - 1 })
			else shown.delete(notePath)
		}
	}, [notePath])

	const getSnapshot = () => (notePath ? shown.get(notePath)?.threads : null) ?? noThreads
	return useSyncExternalStore(subscribe, getSnapshot, getSnapshot)
}

export async function replyToComment(
	notePath: string,
	thread: string,
	text: string,
): Promise<void> {
	show(notePath, await reply(notePath, thread, getCommentAuthor(), text, listNotePeople()))
}

export async function resolveComment(
	notePath: string,
	thread: string,
	isResolved: boolean,
): Promise<void> {
	show(notePath, await resolve(notePath, thread, getCommentAuthor(), isResolved))
}
