import type { HotkeyOverride, HotkeyOverrides, ParsedHotkey } from "./hotkeyTypes"

function splitHotkey(hotkeyString: string): string[] {
	const keys = hotkeyString.toLowerCase().trim()
	if (keys === "+") return ["+"]
	const isPlusKey = keys.endsWith("++")
	const parts = (isPlusKey ? keys.slice(0, -2) : keys).split("+").map((part) => part.trim())
	return isPlusKey ? [...parts, "+"] : parts
}

export function parseHotkey(hotkeyString: string): ParsedHotkey {
	const parts = splitHotkey(hotkeyString)
	return {
		mod: parts.includes("mod"),
		shift: parts.includes("shift"),
		alt: parts.includes("alt"),
		ctrl: parts.includes("ctrl"),
		meta: parts.includes("meta"),
		key: parts.filter((p) => !["mod", "shift", "alt", "ctrl", "meta"].includes(p))[0] ?? "",
	}
}

function isUsableHotkey(keys: unknown): keys is string {
	if (typeof keys !== "string") return false
	return keys.trim() === "" || /^\S+$/.test(parseHotkey(keys).key)
}

/** Reads overrides that people and other versions wrote. An invalid part counts as absent. */
export function parseHotkeyOverrides(stored: unknown): HotkeyOverrides {
	if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return {}
	const overrides: HotkeyOverrides = {}
	for (const [id, value] of Object.entries(stored)) {
		if (typeof value !== "object" || value === null) continue
		const { keys, enabled } = value as Record<string, unknown>
		const override: HotkeyOverride = {}
		if (isUsableHotkey(keys)) override.keys = keys
		if (typeof enabled === "boolean") override.enabled = enabled
		if (Object.keys(override).length > 0) overrides[id] = override
	}
	return overrides
}
