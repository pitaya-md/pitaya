import type { ConflictInfo } from "@pitaya/platform"
import { decodeText, utf8Encode } from "./bytes"
import type { SyncDb } from "./db"
import {
	conflictMarkers,
	hasConflictMarkers,
	isMarkdown,
	isMergeableText,
	mergeJson,
	mergeMarkdown,
	takeConflictSide,
} from "./merge"
import { syncRuntime } from "./runtime"
import { resolveInVault } from "./util"

export type AutoMergeResult =
	| { kind: "merged"; content: Uint8Array }
	/**
	 * `content` holds both versions between conflict markers, or only the local one when a version is
	 * not text. `keepingLocal` settles the conflict in favor of the local version.
	 */
	| { kind: "conflict"; content: Uint8Array; keepingLocal: Uint8Array }

function conflict(content: string, keepingLocal: string): AutoMergeResult {
	return {
		kind: "conflict",
		content: utf8Encode(content),
		keepingLocal: utf8Encode(keepingLocal),
	}
}

export async function attemptAutoMerge(
	path: string,
	local: Uint8Array,
	remote: Uint8Array,
	loadAncestor: () => Promise<Uint8Array | null>,
): Promise<AutoMergeResult> {
	if (!isMergeableText(path)) return { kind: "merged", content: local }

	const localText = decodeText(local)
	const remoteText = decodeText(remote)
	if (localText === null || remoteText === null) {
		return { kind: "conflict", content: local, keepingLocal: local }
	}
	const ancestor = await loadAncestor()
	const ancestorText = ancestor && decodeText(ancestor)
	if (ancestorText === null) return conflict(conflictMarkers(localText, remoteText), localText)

	if (isMarkdown(path)) {
		const result = mergeMarkdown(ancestorText, localText, remoteText)
		return result.kind === "clean"
			? { kind: "merged", content: utf8Encode(result.content) }
			: conflict(result.content, result.keepingLocal)
	}

	try {
		const result = mergeJson(ancestorText, localText, remoteText)
		return { kind: "merged", content: utf8Encode(result.content) }
	} catch {
		return conflict(conflictMarkers(localText, remoteText), localText)
	}
}

async function readText(vaultPath: string, path: string): Promise<string | null> {
	try {
		return decodeText(await syncRuntime().fs.readFile(resolveInVault(vaultPath, path)))
	} catch {
		return null
	}
}

export async function getAllConflicts(db: SyncDb, vaultPath: string): Promise<ConflictInfo[]> {
	return await Promise.all(
		db.listConflicts().map(async (state) => {
			const text = await readText(vaultPath, state.filePath)
			const marked = text !== null && hasConflictMarkers(text)
			const local = marked ? takeConflictSide(text, "local") : null
			return {
				filePath: state.filePath,
				localHash: state.localHash ?? "",
				remoteHash: state.remoteHash ?? "",
				ancestorHash: state.ancestorHash,
				localContent: local ?? text,
				remoteContent: marked ? takeConflictSide(text, "remote") : null,
			}
		}),
	)
}
