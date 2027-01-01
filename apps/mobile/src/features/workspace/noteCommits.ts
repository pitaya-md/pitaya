export interface NoteCommit {
	body: string
	filePath: string
	revision: number
}

/** Sends what a person types, and remembers the notes whose last text the app did not accept. */
export function createNoteCommits(
	send: (commit: NoteCommit) => Promise<number>,
	onSettled: (error: unknown) => void,
) {
	const lost = new Set<string>()
	const accepted = new Map<string, number>()
	let pending: NoteCommit | null = null
	let onTheirWay = 0
	let underWay: Promise<unknown> = Promise.resolve()

	async function deliver(commit: NoteCommit): Promise<void> {
		onTheirWay += 1
		try {
			accepted.set(commit.filePath, await send(commit))
			lost.delete(commit.filePath)
			onSettled(null)
		} catch (error) {
			lost.add(commit.filePath)
			onSettled(error)
		} finally {
			onTheirWay -= 1
		}
	}

	async function flush(): Promise<void> {
		const commit = pending
		pending = null
		if (commit) underWay = Promise.all([underWay, deliver(commit)])
		await underWay
	}

	return {
		flush,
		/** The first revision that has all the accepted text of the note. */
		acceptedRevision: (filePath: string) => accepted.get(filePath) ?? 0,
		startOver(filePath: string): void {
			accepted.delete(filePath)
		},
		hasText: () => pending !== null || onTheirWay > 0,
		hold(commit: NoteCommit): void {
			pending = commit
		},
		/** Fails when text of the note was lost, also in a commit that left before this call. */
		async finish(filePath: string): Promise<void> {
			await flush()
			if (lost.delete(filePath)) throw new Error("The last text of the note was not accepted.")
		},
	}
}
