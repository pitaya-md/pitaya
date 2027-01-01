import { useState } from "react"

import { createQuietScroll } from "@/features/note/quietScroll"
import { useScreenReader } from "@/hooks/useScreenReader"

/**
 * Whether the buttons around a note show. They leave the text alone while somebody writes or reads on,
 * but never hide from a screen reader, which cannot scroll to bring them back.
 */
export function useQuietControls({ isHeld, isWriting }: { isHeld: boolean; isWriting: boolean }) {
	const hasScreenReader = useScreenReader()
	const [isAway, setIsAway] = useState(false)
	const [wasWriting, setWasWriting] = useState(isWriting)
	const [onScrolled] = useState(() => createQuietScroll(setIsAway))
	if (wasWriting !== isWriting) {
		setWasWriting(isWriting)
		setIsAway(false)
	}
	return { areShown: hasScreenReader || isHeld || !(isWriting || isAway), onScrolled }
}
