import { normalizeUnicode } from "@pitaya/platform/utils"
import type { SyncDb } from "./db"

const HELD_PATHS_META = "heldPaths"

function readHeldPaths(db: SyncDb): string[] {
	const stored = db.getMeta(HELD_PATHS_META)
	if (stored) return JSON.parse(stored) as string[]
	return db
		.listFileStates()
		.map((state) => state.filePath)
		.filter(isDecomposedPath)
		.map(normalizeUnicode)
}

export function isDecomposedPath(path: string): boolean {
	return normalizeUnicode(path) !== path
}

/**
 * Notes the server stores under a decomposed name. Uploading the local file under its NFC path
 * would create a second note, so these paths do not sync until the server copy is renamed.
 */
export class HeldPaths {
	private paths: Set<string>

	constructor(private readonly db: SyncDb) {
		this.paths = new Set(readHeldPaths(db))
	}

	has(path: string): boolean {
		return this.paths.has(path) || isDecomposedPath(path)
	}

	replace(paths: Iterable<string>): void {
		this.paths = new Set(paths)
		this.save()
	}

	hold(path: string): void {
		this.paths.add(path)
		this.save()
	}

	release(path: string): void {
		if (this.paths.delete(path)) this.save()
	}

	private save(): void {
		this.db.setMeta(HELD_PATHS_META, JSON.stringify([...this.paths]))
	}
}
