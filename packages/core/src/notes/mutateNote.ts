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

/** The change starts again when a person types or a sync writes meanwhile. */
export function mutateNote(
	path: string,
	transform: (content: string) => string | Promise<string>,
	options: { allowMissing?: boolean; historyReason?: LocalVersionReason } = {},
): Promise<NoteMutation | null> {
	return enqueue(path, async () => {
		while (true) {
			const previous = await readNote(path, options.allowMissing ?? false)
			const next = await transform(previous)
			const entry = noteCache.getEntry(path)
			if (entry && entry.content !== previous) continue
			if (next === previous) return null
			if (entry) noteCache.writeExternal(path, next)
			else if (!(await getPlatform().fs.editFile(path, previous, next))) continue
			void captureLocalVersion(path, previous, options.historyReason ?? "external")
			return { previous, next }
		}
	})
}
