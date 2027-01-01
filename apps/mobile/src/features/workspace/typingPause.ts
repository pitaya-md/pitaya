const AFTER_INPUT_MS = 500
const INSIDE_WORD_MS = 5000

export interface TypingPause {
	/** Runs the work at once, or when the person stops typing. */
	whenPaused(work: () => void): void
	dispose(): void
}

/**
 * A phone keyboard finds the word that it is writing by its place in the text. When the text before
 * that word changes, the next key replaces other letters, so such changes wait for a pause.
 */
export function watchTypingPause(target: EventTarget): TypingPause {
	let lastInput = Number.NEGATIVE_INFINITY
	let isInsideWord = false
	let waiting: (() => void) | null = null
	let timer: ReturnType<typeof setTimeout> | null = null

	const onInput = () => {
		lastInput = Date.now()
	}
	const onWordStart = () => {
		isInsideWord = true
		onInput()
	}
	const onWordEnd = () => {
		isInsideWord = false
		onInput()
		if (waiting) run()
	}

	function run(): void {
		if (timer) clearTimeout(timer)
		timer = null
		const left = lastInput + (isInsideWord ? INSIDE_WORD_MS : AFTER_INPUT_MS) - Date.now()
		if (left > 0) {
			timer = setTimeout(run, left)
			return
		}
		const work = waiting
		waiting = null
		work?.()
	}

	target.addEventListener("beforeinput", onInput, true)
	target.addEventListener("compositionstart", onWordStart, true)
	target.addEventListener("compositionend", onWordEnd, true)

	return {
		whenPaused(work) {
			waiting = work
			run()
		},
		dispose() {
			if (timer) clearTimeout(timer)
			waiting = null
			target.removeEventListener("beforeinput", onInput, true)
			target.removeEventListener("compositionstart", onWordStart, true)
			target.removeEventListener("compositionend", onWordEnd, true)
		},
	}
}
