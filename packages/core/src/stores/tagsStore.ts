import { getPlatform, type VaultTag } from "@pitaya/platform"
import { mapWithConcurrency } from "@pitaya/platform/utils"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { noteCache } from "../noteCache"
import { mutateNote } from "../notes/mutateNote"
import { renameTagInContent, setTagsInFrontmatter } from "../utils/frontmatter"
import { oneAtATime } from "../utils/oneAtATime"
import { getLocalVaultState } from "../vault/vaultStateFiles"
import { assertVaultPathWritable, canWriteVaultPath } from "./accessStore"
import { useVaultStore } from "./vaultStore"

export interface TagsState {
	/** Each tag before those below it. Empty until the notes were read. */
	tags: readonly VaultTag[]
	tagColors: Record<string, string>

	/** Reads the tags that the notes have on the disk now. */
	refresh: () => Promise<void>
	setTagColor: (vaultPath: string, tag: string, color: string | null) => Promise<void>
	loadTagColors: (vaultPath: string) => Promise<void>
	setTagsForFile: (filePath: string, tags: string[]) => Promise<void>
	renameTag: (vaultPath: string, oldTag: string, newTag: string) => Promise<number>
}

const TAG_RENAME_CONCURRENCY = 4

let usedTagsCache: { tags: readonly VaultTag[]; used: readonly VaultTag[] } | null = null

/** The tags that a note has, without those that exist only for the ones below them. */
export function selectUsedTags({ tags }: Pick<TagsState, "tags">): readonly VaultTag[] {
	if (usedTagsCache?.tags !== tags) {
		const used = tags
			.filter(({ notes }) => notes > 0)
			.sort((a, b) => b.notes - a.notes || a.tag.localeCompare(b.tag))
		usedTagsCache = { tags, used }
	}
	return usedTagsCache.used
}

function isTagOrDescendant(candidate: string, tag: string): boolean {
	return candidate === tag || candidate.startsWith(`${tag}/`)
}

function saveTagColorsToDisk(vaultPath: string, colors: Record<string, string>): void {
	void getLocalVaultState(vaultPath)
		.update((state) => ({ ...state, tagColors: colors }))
		.catch(() => undefined)
}

export const useTagsStore = create<TagsState>()(
	devtools(
		(set, get) => ({
			tags: [],
			tagColors: {},

			refresh: oneAtATime(async () => {
				const vaultPath = useVaultStore.getState().vault?.path
				if (!vaultPath) return
				const tags = await getPlatform().noteIndex.tags(vaultPath)
				if (useVaultStore.getState().vault?.path === vaultPath) set({ tags })
			}),

			setTagColor: async (vaultPath, tag, color) => {
				const { tagColors } = get()
				const newColors = { ...tagColors }
				if (color) {
					newColors[tag] = color
				} else {
					delete newColors[tag]
				}
				set({ tagColors: newColors })
				saveTagColorsToDisk(vaultPath, newColors)
			},

			loadTagColors: async (vaultPath) => {
				set({ tagColors: (await getLocalVaultState(vaultPath).read()).tagColors })
			},

			setTagsForFile: async (filePath, tags) => {
				assertVaultPathWritable(filePath)
				await mutateNote(filePath, (content) => setTagsInFrontmatter(content, tags))
			},

			renameTag: async (vaultPath, oldTag, newTag) => {
				const from = oldTag.trim().replace(/^#/, "").toLowerCase()
				const to = newTag.trim().replace(/^#/, "")
				if (!from || !to || from === to.toLowerCase()) return 0
				await noteCache.flushAll()
				const tagged = await getPlatform().noteIndex.taggedNotes(vaultPath, from)
				let renamed = 0
				await mapWithConcurrency(tagged, TAG_RENAME_CONCURRENCY, async ({ path }) => {
					if (!canWriteVaultPath(path)) return
					const mutation = await mutateNote(path, (content) =>
						renameTagInContent(content, from, to),
					)
					if (!mutation) return
					await noteCache.flush(path)
					renamed++
				})
				for (const [tag, color] of Object.entries(get().tagColors)) {
					if (!isTagOrDescendant(tag, from)) continue
					await get().setTagColor(vaultPath, `${to.toLowerCase()}${tag.slice(from.length)}`, color)
					await get().setTagColor(vaultPath, tag, null)
				}
				await get()
					.refresh()
					.catch((error) => console.warn("[tags] the tags were not read after an edit:", error))
				return renamed
			},
		}),
		{ name: "tagsStore" },
	),
)
