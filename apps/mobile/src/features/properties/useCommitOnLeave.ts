import { useEffect, useEffectEvent, useRef } from "react"

/** A screen that closes takes the field away before it loses the focus. */
export function useCommitOnLeave(onCommit: ((value: string) => void) | undefined) {
	const typed = useRef<string | null>(null)
	const leave = useEffectEvent(() => {
		if (typed.current !== null) onCommit?.(typed.current)
	})
	useEffect(() => () => leave(), [])

	return {
		commit(value: string) {
			typed.current = null
			onCommit?.(value)
		},
		type(value: string) {
			typed.current = value
		},
	}
}
