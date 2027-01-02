import { describe, expect, it } from "vitest"

import {
	createDefaultSyncPreferences,
	normalizeSyncPreferences,
	shouldIgnoreSyncPath,
	shouldSkipSyncDirectory,
	syncPathPatternMatches,
} from "@/sync/syncRules"
import { hashBytes } from "@/utils/hash"

const PATTERNS = [
	"private/",
	"/private/",
	"team/private",
	"*.tmp",
	"**/drafts",
	"drafts/**",
	"team/**/x?.md",
	"a*b*c.md",
	"**",
	"/",
	"!",
	"# comment",
	"!team/private/keep.md",
	"./team//private/",
	"\\team\\private\\",
	"  spaced name/ ",
	"\ufeffbom.md",
	"!  ! odd",
	"/**/x1.md",
	"team/*",
	"ç?o",
]

const PATHS = [
	"",
	"/",
	"note.md",
	"/note.md",
	"private",
	"private/a.md",
	"team/private/a.md",
	"team/private/keep.md",
	"team\\private\\a.md",
	"team/x1.md",
	"team/deep/er/x1.md",
	"drafts",
	"drafts/a/b.md",
	"x/drafts/a.md",
	"file.tmp",
	"aXbYbZc.md",
	"spaced name/a.md",
	"bom.md",
	"! odd",
	"ção",
	"photo.PNG",
	"dir.png/note.md",
	".png",
	"a..png",
	".DS_Store",
	"team/Thumbs.db",
	".pitaya",
	"nested/.pitaya",
	".pitaya/app.json",
	".pitaya/hotkeys.json",
	".pitaya/workspace.json",
	".pitaya/plugins.sync.json",
	".pitaya/themes.sync.json",
	".pitaya/bookmarks.json",
	".pitaya/inbox.md",
	".pitaya/schema",
	".pitaya/schema/properties.json",
	".pitaya/schema/other.json",
	".pitaya/comments",
	".pitaya/comments/a/b.json",
	".pitaya/comments/a/b.md",
	".pitaya/local.json",
	".pitaya/cache/a.json",
	".pitaya/plugin-data/a/storage.json",
	".pitaya/cache",
	"nested/.pitaya/app.json",
	".pitaya/x/.pitaya/app.json",
	".pitayax/app.json",
]

describe("sync rule fixtures", () => {
	it("produces the decisions the Rust client reproduces", async () => {
		const preferences = [
			createDefaultSyncPreferences(),
			{
				...createDefaultSyncPreferences(),
				syncSettings: true,
				syncWorkspace: true,
				syncThemeMetadata: true,
				ignoreImages: true,
				excludedPaths: PATTERNS.filter((pattern) => pattern !== "**"),
			},
			{
				...createDefaultSyncPreferences(),
				syncHotkeys: true,
				syncPluginMetadata: true,
				syncBookmarks: true,
				excludedPaths: ["**", "!team/", "!*.md", "team/private/"],
			},
		].map((value) => ({
			preferences: value,
			normalized: normalizeSyncPreferences({
				...value,
				excludedPaths: [...value.excludedPaths, ...value.excludedPaths],
			}),
			ignored: PATHS.filter((path) => shouldIgnoreSyncPath(path, value)),
			skipped: PATHS.filter((path) => shouldSkipSyncDirectory(path, value)),
		}))
		const patterns = PATTERNS.map((pattern) => ({
			pattern,
			matches: PATHS.filter((path) => syncPathPatternMatches(path, pattern)),
		}))
		const hashes = ["", "a", "ção 🔋\r\n", "x".repeat(5000)].map((text) => ({
			text,
			hash: hashBytes(text),
		}))
		await expect(
			`${JSON.stringify({ paths: PATHS, preferences, patterns, hashes }, null, "\t")}\n`,
		).toMatchFileSnapshot("../../../../../fixtures/sync/typescript/rules.json")
	})
})
