import { askCoreNow } from "@/platform/core"
import { useAccessStore } from "@/stores/accessStore"
import { canChangeTagColors } from "@/stores/tagsStore"
import type { MobileColors } from "@/theme/themeLook"

export interface TagColorChoice {
	label: string
	value: string | null
}

let choices: TagColorChoice[] | null = null

/** The colors of the desktop, and none. */
export function getTagColorChoices(): TagColorChoice[] {
	choices ??= [
		...askCoreNow((core) => core.tagPalette()).map(({ color, name }) => ({
			label: name,
			value: color,
		})),
		{ label: "No colour", value: null },
	]
	return choices
}

/** A color counts for everyone in the vault, so who only views it chooses none. */
export function useCanChangeTagColors(vaultPath: string): boolean {
	return useAccessStore(() => canChangeTagColors(vaultPath))
}

export function resolveTagColor(color: string | null | undefined, colors: MobileColors): string {
	return color ?? colors.tertiaryLabel
}
