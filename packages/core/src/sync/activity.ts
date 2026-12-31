import type { SyncActivity, SyncActivityKind } from "@pitaya/platform"

const CHANGES_FILE_HERE: ReadonlySet<SyncActivityKind> = new Set([
	"downloaded",
	"merged",
	"renamedHere",
	"replaced",
	"resolved",
	"restored",
	"trashedHere",
])

export function changesFileHere(activity: SyncActivity): boolean {
	return activity.path !== "" && CHANGES_FILE_HERE.has(activity.kind)
}
