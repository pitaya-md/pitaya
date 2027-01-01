import { getPlatform } from "@pitaya/platform"
import { captureLocalVersion, type LocalVersionReason } from "../history/localHistory"
import { noteCache } from "../noteCache"
import { pathExists } from "../utils/createdNote"

export interface NoteMutation {
	previous: string
	next: string
}

const mutationQueues = new Map<string, Promise<unknown>>()

function enqueue<T>(path: string, task: () => Promise<T>): Promise<T> {
	const previous = mutationQueues.get(path) ?? Promise.resolve()
	const next = previous.catch(() => undefined).then(task)
	mutationQueues.set(path, next)
	void next.finally(() => {
		if (mutationQueues.get(path) === next) mutationQueues.delete(path)
	})
	return next
}

async function readNote(path: string, allowMissing: boolean): Promise<string> {
	const entry = noteCache.getEntry(path)
	if (entry) return entry.content
	try {
		return await getPlatform().fs.readFile(path)
	} catch (error) {
		if (allowMissing && !(await pathExists(path))) return ""
		throw error
	}
}

/** A change that takes time starts again when a person types meanwhile. */
export function mutateNote(
	path: string,
	transform: (content: string) => string | Promise<string>,
	options: { allowMissing?: boolean; historyReason?: LocalVersionReason } = {},
): Promise<NoteMutation | null> {
	return enqueue(path, async () => {
		let previous: string
		let next: string
		do {
			previous = await readNote(path, options.allowMissing ?? false)
			next = await transform(previous)
		} while ((noteCache.getEntry(path)?.content ?? previous) !== previous)
		if (next === previous) return null
		void captureLocalVersion(path, previous, options.historyReason ?? "external")
		if (noteCache.getEntry(path)) noteCache.writeExternal(path, next)
		else await getPlatform().fs.atomicWriteFile(path, next)
		return { previous, next }
	})
}
