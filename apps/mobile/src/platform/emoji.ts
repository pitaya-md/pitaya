import { askCoreNow } from "./core"

export interface EmojiGroup {
	/** Empty for what a search finds. */
	title: string
	emoji: { text: string; name: string }[]
}

/** All emoji in groups, or the best fits for a query first. */
export function findEmoji(query: string): EmojiGroup[] {
	return JSON.parse(askCoreNow((core) => core.findEmoji(query)))
}
