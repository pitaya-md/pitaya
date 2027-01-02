import { useEffect, useState } from "react"

import type { FoundNote } from "@/platform/search"
import { useVaultStore } from "@/stores/vaultStore"
import { getErrorMessage } from "@/utils/reportAppError"

interface Answer {
	error: string | null
	notes: FoundNote[]
	request: string
}

const DEBOUNCE_MS = 150
const NO_NOTES: FoundNote[] = []
const NO_ANSWER: Answer = { error: null, notes: NO_NOTES, request: "" }

/** Asks `search`, a function outside of the component, for the notes of `query`. */
export function useFoundNotes(
	search: (vaultPath: string, query: string, limit: number) => Promise<FoundNote[]>,
	query: string,
	limit: number,
): { error: string | null; notes: FoundNote[]; pending: boolean } {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? "")
	const [answer, setAnswer] = useState(NO_ANSWER)
	const request = query && vaultPath ? `${vaultPath}\n${query}` : ""

	useEffect(() => {
		if (!request) return
		let canceled = false
		const timer = setTimeout(() => {
			search(vaultPath, query, limit).then(
				(notes) => {
					if (!canceled) setAnswer({ error: null, notes, request })
				},
				(error: unknown) => {
					if (!canceled) setAnswer({ error: getErrorMessage(error), notes: NO_NOTES, request })
				},
			)
		}, DEBOUNCE_MS)
		return () => {
			canceled = true
			clearTimeout(timer)
		}
	}, [limit, query, request, search, vaultPath])

	const { error, notes } = answer.request === request ? answer : NO_ANSWER
	return { error, notes, pending: answer.request !== request && request !== "" }
}
