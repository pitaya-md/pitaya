import { useEffect, useState } from "react"

import { compareTexts, type TextChange } from "@/platform/noteVersions"

/** What differs between two texts, or `null` until it is known. */
export function useTextChanges(before: string | null, after: string | null): TextChange[] | null {
	const [compared, setCompared] = useState<{
		before: string
		after: string
		changes: TextChange[]
	} | null>(null)

	useEffect(() => {
		if (before === null || after === null) return
		let isCanceled = false
		void compareTexts(before, after).then((changes) => {
			if (!isCanceled) setCompared({ after, before, changes })
		})
		return () => {
			isCanceled = true
		}
	}, [after, before])

	return compared?.before === before && compared.after === after ? compared.changes : null
}
