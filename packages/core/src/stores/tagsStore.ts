import { getPlatform, type VaultTag } from "@pitaya/platform"
import { joinPath, mapWithConcurrency, VAULT_FILES } from "@pitaya/platform/utils"
import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { noteCache } from "../noteCache"
import { mutateNote } from "../notes/mutateNote"
import { renameTagInContent, setTagsInFrontmatter } from "../utils/frontmatter"
import { oneAtATime } from "../utils/oneAtATime"
import { assertVaultPathWritable, canWriteVaultPath } from "./accessStore"
import { useVaultStore } from "./vaultStore"

export interface TagsState {
	/** Each tag before those below it. Empty until the notes were read. */
	tags: readonly VaultTag[]
	tagColors: Record<string, string>

	/** Reads the tags that the notes have on the disk now, and their colors. */
	refresh: () => Promise<void>
	setTagColor: (vaultPath: string, tag: string, color: string | null) => Promise<void>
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

/** Whether this person may choose colors, which count for everyone in the vault. */
export function canChangeTagColors(vaultPath: string): boolean {
	return canWriteVaultPath(joinPath(vaultPath, VAULT_FILES.propertySchema))
}

function isTagOrDescendant(candidate: string, tag: string): boolean {
	return candidate === tag || candidate.startsWith(`${tag}/`)
}

export const useTagsStore = create<TagsState>()(
	devtools(
		(set, get) => ({
			tags: [],
			tagColors: {},

			refresh: oneAtATime(async () => {
				const vaultPath = useVaultStore.getState().vault?.path
				if (!vaultPath) return
				const { noteIndex } = getPlatform()
				const [tags, tagColors] = await Promise.all([
					noteIndex.tags(vaultPath),
					noteIndex.tagColors(vaultPath).catch((error: unknown) => {
						console.warn("[tags] the colors were not read:", error)
						return get().tagColors
					}),
				])
				if (useVaultStore.getState().vault?.path === vaultPath) set({ tags, tagColors })
			}),

			setTagColor: async (vaultPath, tag, color) => {
				const chosen = color ? { [tag]: color } : {}
				const tagColors = await getPlatform().noteIndex.changeTagColors(vaultPath, [tag], chosen)
				if (useVaultStore.getState().vault?.path === vaultPath) set({ tagColors })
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
				const { tagColors } = get()
				const moved = Object.entries(tagColors).filter(([tag]) => isTagOrDescendant(tag, from))
				if (moved.length > 0 && canChangeTagColors(vaultPath)) {
					const renamed = moved.map(([tag, color]) => {
						const name = `${to.toLowerCase()}${tag.slice(from.length)}`
						return [name, tagColors[name] ?? color]
					})
					await getPlatform().noteIndex.changeTagColors(
						vaultPath,
						moved.map(([tag]) => tag),
						Object.fromEntries(renamed),
					)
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
