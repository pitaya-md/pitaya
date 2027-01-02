import { describe, expect, it } from "vitest"

import { parseHotkey, parseHotkeyOverrides } from "@/commands/hotkeyParser"

const SHORTCUTS = [
	"",
	"  ",
	"mod+n",
	"mod+shift+F",
	"Shift+Mod+f",
	"mod+alt+ArrowLeft",
	"ctrl+Tab",
	"meta+k",
	"mod+ctrl+meta+shift+alt+x",
	"F2",
	"Delete",
	"mod+space",
	"mod+-",
	"mod+=",
	"mod+`",
	"mod+\\",
	"mod+shift+{",
	"mod+,",
	"+",
	"mod++",
	"mod+shift++",
	"mod + k",
	" mod+k ",
	"mod",
	"mod+",
	"+k",
	"mod++k",
	"mod+a+b",
	"mod+k mod+b",
	"mod+ç",
]

const OVERRIDES = [
	{},
	[],
	null,
	"mod+n",
	{
		"file.new": { keys: "mod+shift+n", enabled: true },
		"view.search": { keys: "", enabled: true },
		"app.settings": { enabled: false },
		"view.zoom-in": { keys: "mod++" },
		"plugin:unknown": { keys: "mod+u", enabled: true, note: "kept" },
	},
	{
		a: null,
		b: "mod+b",
		c: { keys: 3, enabled: true },
		d: { keys: "mod+d", enabled: "yes" },
		e: { keys: "mod+" },
		f: {},
		g: [],
		h: { keys: "mod+h", enabled: null },
	},
]

describe("hotkey fixtures", () => {
	it("reads shortcuts and overrides as the Rust app does", async () => {
		const shortcuts = SHORTCUTS.map((text) => ({ text, parsed: parseHotkey(text) }))
		const overrides = OVERRIDES.map((stored) => ({ stored, read: parseHotkeyOverrides(stored) }))
		await expect(`${JSON.stringify({ shortcuts, overrides }, null, "\t")}\n`).toMatchFileSnapshot(
			"../../../../../fixtures/settings/hotkeys.json",
		)
	})
})
