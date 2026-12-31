import { describe, expect, it } from "vitest"
import { SETTINGS_FIELDS } from "../settingsFields"
import { type SettingsSearchItem, searchSettings } from "../settingsSearch"
import { AppSettingsSchema, GlobalAppSettingsSchema, parseStoredSettings } from "../types"

const FILES = { vault: AppSettingsSchema, device: GlobalAppSettingsSchema } as const
type FileName = keyof typeof FILES

const VALUES = [
	null,
	true,
	false,
	0,
	-1,
	1,
	1.5,
	2,
	2.0001,
	2.5,
	7.999,
	8,
	8.001,
	9.99,
	10,
	14.5,
	24,
	24.01,
	999,
	1000,
	2000,
	1e15,
	"",
	" ",
	"1.5",
	"true",
	"default",
	"light",
	"Dark",
	"dark",
	"system",
	"full",
	"writing",
	"root",
	"same",
	"custom",
	"stable",
	"beta",
	"at",
	"5",
	"15",
	"60",
	"30",
	"00:00",
	"09:00",
	"9:00",
	"23:59",
	"24:00",
	"12:60",
	"12:30 ",
	"٠٩:٠٠",
	"yyyy-MM-dd",
	"wide",
	"Ação ☕",
	[],
	["dist", "ção"],
	["dist", 1],
	{},
	{ light: true },
]

const STORED: { file: FileName; stored: unknown }[] = [
	{ file: "vault", stored: {} },
	{ file: "vault", stored: [] },
	{ file: "vault", stored: null },
	{ file: "vault", stored: "settings" },
	{ file: "vault", stored: { appearance: null, editor: [], files: "x", tasks: { sound: true } } },
	{
		file: "vault",
		stored: {
			appearance: { colorscheme: "dark", editorFontSize: "18", theme: "gruvbox", future: 1 },
			editor: { tabSize: 99, useSpaces: false, wordWrap: "no" },
			files: { excludePatterns: ["build", 3], hideHiddenFiles: false },
			future: { enabled: true },
		},
	},
	{ file: "vault", stored: { tasks: { digestTime: "8:30", quietHoursStart: "23:15" } } },
	{
		file: "device",
		stored: { appearance: { nativeWindowEffects: 0, workspaceMode: "writing" }, updates: null },
	},
	{
		file: "device",
		stored: { plugins: { allowCommunity: true }, updates: { channel: "nightly" } },
	},
]

const QUERIES = [
	"",
	"font",
	"FONT size",
	"theme",
	"acceNt cólor",
	"tab",
	"vim",
	"save",
	"night",
	"remind time",
	"daily note",
	"interface",
	"  images  folder ",
	"é",
	"nothing matches this",
]

function withoutDeviceKeys(settings: Record<string, object>) {
	const { plugins, updates, appearance, ...rest } = settings
	const { nativeWindowEffects, workspaceMode, ...vaultAppearance } = appearance as Record<
		string,
		unknown
	>
	return { appearance: vaultAppearance, ...rest }
}

function read(file: FileName, stored: unknown) {
	const settings = parseStoredSettings(FILES[file], stored)
	return file === "vault" ? withoutDeviceKeys(settings) : settings
}

function accepts(file: FileName, section: string, key: string, value: unknown): boolean {
	return FILES[file].safeParse({ [section]: { [key]: value } }).success
}

const searchItems: SettingsSearchItem[] = SETTINGS_FIELDS.map((field) => ({
	id: field.id,
	pageKey: field.pageKey,
	kind: "field",
	label: field.label,
	path: [field.section],
	description: field.description,
	keywords: field.keywords,
}))

describe("settings fixtures", () => {
	it("reads the files as the Rust app does", async () => {
		const keys = (["vault", "device"] as const).flatMap((file) =>
			Object.entries(read(file, {})).flatMap(([section, values]) =>
				Object.entries(values as object).map(([key, defaultValue]) => ({
					file,
					section,
					key,
					default: defaultValue,
					accepted: VALUES.filter((value) => accepts(file, section, key, value)),
				})),
			),
		)
		const files = STORED.map(({ file, stored }) => ({ file, stored, read: read(file, stored) }))
		await expect(
			`${JSON.stringify({ values: VALUES, keys, files }, null, "\t")}\n`,
		).toMatchFileSnapshot("../../../../fixtures/settings/values.json")
	})

	it("lists and finds the fields as the Rust app does", async () => {
		const searches = QUERIES.map((query) => ({
			query,
			results: searchSettings(searchItems, query, SETTINGS_FIELDS.length).map((result) => ({
				id: result.item.id,
				score: result.score,
				marked: result.labelRanges.map(({ start, end }) => result.item.label.slice(start, end)),
			})),
		}))
		await expect(
			`${JSON.stringify({ fields: SETTINGS_FIELDS, searches }, null, "\t")}\n`,
		).toMatchFileSnapshot("../../../../fixtures/settings/fields.json")
	})
})
