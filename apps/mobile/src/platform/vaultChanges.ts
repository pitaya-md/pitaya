import { joinPath } from "@pitaya/platform/utils"

import type { CoreFileChange } from "../../modules/pitaya-core"
import { type CorePath, toCoreFileEntry } from "./coreVaults"
import { emitSyntheticWatchEvent } from "./watcher"

/** Tells the app what the core changed in a vault. */
export function announceChange(vault: CorePath, change: CoreFileChange): void {
	const root = vault.root.logicalPath
	if (change.kind === "renamed") {
		const movedTo = joinPath(root, change.path)
		emitSyntheticWatchEvent(joinPath(root, change.from), "deleted", { movedTo })
		emitSyntheticWatchEvent(movedTo, "created")
		return
	}
	const entry =
		change.kind === "modified" && change.entry ? toCoreFileEntry(vault, change.entry) : undefined
	emitSyntheticWatchEvent(joinPath(root, change.path), change.kind, { entry })
}
