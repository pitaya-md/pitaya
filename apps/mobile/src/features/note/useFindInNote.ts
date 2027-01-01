import { useFocusEffect } from "expo-router"
import { useCallback, useRef, useState } from "react"

import { type FindResult, noteEditors } from "@/features/editor/noteEditors"
import { findRequest } from "@/features/note/findRequest"

const EMPTY_RESULT: FindResult = { current: 0, total: 0 }

export function useFindInNote() {
	const [open, setOpen] = useState(false)
	const [query, setQueryState] = useState("")
	const [result, setResult] = useState<FindResult>(EMPTY_RESULT)
	const requestRef = useRef(0)

	useFocusEffect(useCallback(() => findRequest.answerWith(() => setOpen(true)), []))

	function track(promise: Promise<FindResult>) {
		const request = ++requestRef.current
		void promise.then(
			(next) => {
				if (request === requestRef.current) setResult(next)
			},
			() => {
				if (request === requestRef.current) setResult(EMPTY_RESULT)
			},
		)
	}

	function setQuery(next: string) {
		setQueryState(next)
		track(noteEditors.find(next))
	}

	function step(direction: "next" | "prev") {
		if (!query) return
		track(noteEditors.find(query, direction))
	}

	function show() {
		setOpen(true)
	}

	function close() {
		setOpen(false)
		setQueryState("")
		setResult(EMPTY_RESULT)
		track(noteEditors.find(""))
	}

	return { close, open, query, result, setQuery, show, step }
}

export type FindInNote = ReturnType<typeof useFindInNote>
