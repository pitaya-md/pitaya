/** Above this the title shows, so the controls do too. */
const TOP = 8
const DOWN = 12
const UP = 24

/** Tells whether the controls of a note are away: down the text takes them, and up brings them back. */
export function createQuietScroll(onChange: (isAway: boolean) => void) {
	let last = 0
	let turnedAt = 0
	return (offset: number) => {
		if (offset === last) return
		if (offset > last !== last > turnedAt) turnedAt = last
		last = offset
		if (offset <= TOP || turnedAt - offset > UP) onChange(false)
		else if (offset - turnedAt > DOWN) onChange(true)
	}
}
