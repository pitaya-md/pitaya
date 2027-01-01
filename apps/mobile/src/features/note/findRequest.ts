let show: (() => void) | null = null
let isWaiting = false

/** A command can ask for the search before the screen of the note is there. */
export const findRequest = {
	ask(): void {
		if (show) show()
		else isWaiting = true
	},
	answerWith(next: () => void): () => void {
		show = next
		if (isWaiting) next()
		isWaiting = false
		return () => {
			if (show === next) show = null
		}
	},
}
