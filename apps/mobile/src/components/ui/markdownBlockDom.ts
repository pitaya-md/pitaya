import { getPlatform } from "@pitaya/platform"
import type { DOMProps } from "expo/dom"

/** How a screen that scrolls by itself shows a `MarkdownBlock`. */
export const MARKDOWN_BLOCK_DOM: DOMProps = {
	matchContents: true,
	nestedScrollEnabled: false,
	scrollEnabled: false,
	style: { backgroundColor: "transparent" },
}

export async function openMarkdownLink(url: string): Promise<void> {
	await getPlatform().app.openExternalUrl(url)
}
