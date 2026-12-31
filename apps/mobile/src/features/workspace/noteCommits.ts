export interface NoteCommit {
	body: string
	filePath: string
	revision: number
}

/** Sends what a person types, and remembers the notes whose last text the app did not accept. */
export function createNoteCommits(
	send: (commit: NoteCommit) => Promise<unknown>,
	onSettled: (error: unknown) => void,
) {
	const lost = new Set<string>()
	let pending: NoteCommit | null = null
	let underWay: Promise<unknown> = Promise.resolve()

	async function deliver(commit: NoteCommit): Promise<void> {
		try {
			await send(commit)
			lost.delete(commit.filePath)
			onSettled(null)
		} catch (error) {
			lost.add(commit.filePath)
			onSettled(error)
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
