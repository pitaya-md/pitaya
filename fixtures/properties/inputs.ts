const option = (number: number, label: string, color: string) => ({
	id: `00000000-0000-4000-8000-0000000001${String(number).padStart(2, "0")}`,
	label,
	color,
})

const id = (number: number) => `00000000-0000-4000-8000-0000000000${String(number).padStart(2, "0")}`

const property = (number: number, key: string, type: string, extra: object = {}) => ({
	id: id(number),
	key,
	name: key[0]?.toUpperCase() + key.slice(1),
	type,
	createdAt: "2026-01-02T03:04:05.678Z",
	...extra,
})

const stages = [
	option(1, "Zeta", "gray"),
	option(2, "alpha", "pink"),
	option(3, "Beta 10", "amber"),
	option(4, "Beta 9", "green"),
]

const schema = {
	version: 1,
	properties: [
		property(10, "status", "select", {
			options: stages,
			defaultOptionId: stages[0]?.id,
			optionSort: "manual",
		}),
		property(11, "stage", "select", {
			options: stages.map((item, index) => ({ ...item, id: option(index + 11, "", "").id })),
			optionSort: "alphabetical",
			multiple: true,
		}),
		property(12, "due", "date"),
		property(13, "points", "number"),
		property(14, "done", "checkbox"),
		property(15, "owner", "person", { multiple: true }),
		property(16, "site", "url", { hideWhenEmpty: true }),
		property(17, "created", "created_time"),
		property(18, "edited-by", "last_edited_by"),
		property(19, "rating", "stars:rating"),
		property(20, "Unused", "text"),
		property(21, "uid", "id"),
	],
}

const frontmatterSources = [
	"",
	"Body only\n",
	"---\n---\nBody",
	"---\ntitle: A\n---\nBody\n",
	'---\r\ntitle: "A"\r\nrating: 4 # good\r\n---\r\nBody\r\n',
	"---\n# top\ntitle: 'It''s'   # why\n\ntags: [ a,  b ]\nnested:\n    deep: 1\n    list:\n    - x\n    - y\nlast: |\n  one\n  two\n...\nBody",
	"---\nstatus: draft\ndue: 2026-10-11\nnumber: 0x1F\nempty:\n---\n",
	"---\nbase: &b\n  x: 1\nother:\n  <<: *b\nstatus: old\n---\n",
	"---\n{status: a, due: b}\n---\n",
	"---\nstatus: [\n---\nBody",
	"---\n- a\n---\nBody",
	"---\nstatus: a\nstatus: b\n---\nBody",
	'---\n"quoted key": 1\nstatus: >\n  folded\n  text\nafter: true\n---\n',
]

const frontmatterChanges: { key: string; value?: unknown }[] = [
	{ key: "status", value: "in progress" },
	{ key: "status", value: "" },
	{ key: "status", value: "yes: no # not a comment" },
	{ key: "status", value: "2026-10-11" },
	{ key: "status", value: "12" },
	{ key: "status", value: "true" },
	{ key: "status", value: " padded " },
	{ key: "status", value: "line one\nline two\n" },
	{ key: "status", value: 1.5 },
	{ key: "status", value: 1e21 },
	{ key: "status", value: -3 },
	{ key: "status", value: true },
	{ key: "status", value: null },
	{ key: "status", value: [] },
	{ key: "status", value: ["a", "b, c", "- d"] },
	{ key: "status", value: { a: 1, b: ["x", { y: null }] } },
	{ key: "new key: odd", value: "é 🎉" },
	{ key: "status" },
	{ key: "title" },
	{ key: "missing" },
]

const taskLines = [
	"- [ ] Task",
	"- [x] Task ✅ 2026-10-01",
	"* [X]  Two  spaces #tag ^block",
	"> 1. [ ] Quoted 📅 2026-10-20 09:30 ⏰ 09:00",
	"- [ ] Rent 📅 2026-01-31 ⏰ 2026-01-30 09:00 🔁 every month on the 31st",
	"- [ ] Water 📅 2026-10-09 🔁 every 3 days ^id",
	"- [ ] Gym 🔁 every week when done",
	"- [ ] Leap 📅 2024-02-29 🔁 every year",
	"- [ ] Pills 📅 2026-10-11 🔁 daily [[Note|alias]] tail",
	"- [ ] No date 🔁 weekly",
	"- [ ] ⏰ 08:00 first 📅 2026-10-20",
	"- [ ]",
	"- [ ] ",
	"\t- [ ] Tabbed\t📅 2026-10-20\t⏰ 10:00",
	"Not a task",
]

const taskPatches = [
	undefined,
	{ status: "done", doneDate: "2026-10-11" },
	{ title: "New title" },
	{ due: "2026-12-01" },
	{ due: "2026-12-01", time: "18:00" },
	{ due: null },
	{ reminder: { time: "07:15" }, due: "2026-12-01" },
	{ reminder: { date: "2026-11-30", time: "07:15" } },
	{ reminder: null },
	{ repeat: { unit: "week", interval: 2 } },
	{ repeat: { unit: "month", interval: 1, dayOfMonth: 2, whenDone: true } },
	{ repeat: null },
]

const values: unknown[] = [
	"",
	" ",
	"text",
	"a@b.co",
	"a.b+c@sub.example.com",
	"a..b@example.com",
	".a@example.com",
	"a@example",
	"it's@example.com",
	"a'@example.com",
	"é@example.com",
	"https://example.com/a?b#c",
	"example.com",
	"mailto:a@b.co",
	"javascript:alert(1)",
	"http://",
	"+55 (11) 99999-0000",
	"+1",
	"123",
	"12a",
	"2026-10-11",
	"2026-13-45",
	"2026-1-1",
	"2026-10-11T12:00:00Z",
	"2026-10-11T12:00:00.123456Z",
	"2026-10-11T12:00Z",
	"2026-10-11T12:00:00+02:00",
	"2026-10-11T25:00:00Z",
	"2026-02-30T12:00:00Z",
	0,
	-1.5,
	1e300,
	true,
	false,
	null,
	[],
	["a", "b"],
	["a", 1],
	{ a: 1 },
]

const types = [
	"text",
	"number",
	"select",
	"tags",
	"person",
	"date",
	"checkbox",
	"url",
	"email",
	"phone",
	"created_time",
	"created_by",
	"last_edited_time",
	"last_edited_by",
	"id",
]

const drafts = [
	"",
	"  ",
	" 12 ",
	"1e3",
	"0x10",
	"1e20",
	".5",
	"-0.25",
	"Infinity",
	"1,5",
	"text",
	"example.com/a",
	"HTTPS://example.com",
	"a@b.co",
	"+55 (11) 99999-0000",
	"2026-10-11",
]

const broken = (change: (copy: typeof schema) => void) => {
	const copy = structuredClone(schema)
	change(copy)
	return { schema: copy }
}

const at = (copy: typeof schema, index: number) => copy.properties[index] as Record<string, unknown>

const schemas = [
	{ schema: { version: 1, properties: [] } },
	{ schema },
	{ schema: { version: 2, properties: [] } },
	{ schema: { properties: [] } },
	{ schema: { version: 1 } },
	{ schema: [] },
	broken((copy) => {
		at(copy, 1).id = at(copy, 0).id
	}),
	broken((copy) => {
		at(copy, 1).key = "STATUS"
	}),
	broken((copy) => {
		at(copy, 1).name = "status"
	}),
	broken((copy) => {
		at(copy, 0).defaultOptionId = id(99)
	}),
	broken((copy) => {
		at(copy, 2).defaultOptionId = id(99)
	}),
	broken((copy) => {
		at(copy, 9).defaultOptionId = id(99)
	}),
	broken((copy) => {
		at(copy, 0).options = [stages[0], stages[0]]
	}),
	broken((copy) => {
		at(copy, 0).options = [option(1, " ", "gray")]
	}),
	broken((copy) => {
		at(copy, 0).options = [option(1, "a", "orange")]
	}),
	broken((copy) => {
		at(copy, 0).id = "not-a-uuid"
	}),
	broken((copy) => {
		at(copy, 0).key = "  "
	}),
	broken((copy) => {
		at(copy, 0).name = "  Padded  "
	}),
	broken((copy) => {
		at(copy, 0).createdAt = "2026-01-02"
	}),
	broken((copy) => {
		at(copy, 0).optionSort = "random"
	}),
	broken((copy) => {
		at(copy, 0).multiple = "yes"
	}),
	broken((copy) => {
		Object.assign(at(copy, 2), { key: "Author", type: "text" })
	}),
	broken((copy) => {
		Object.assign(at(copy, 2), { key: "Author", type: "date" })
	}),
]

const definitions = [
	{ action: "create", name: "Next Step!", type: "text" },
	{ action: "create", name: " Status ", type: "select" },
	{ action: "create", name: "日本", type: "date" },
	{ action: "create", name: "Author", type: "person" },
	{ action: "create", name: "Status 2", type: "stars:rating" },
	...[10, 11, 12, 19].flatMap((number) => [
		{ action: "duplicate", id: id(number) },
		{ action: "change-type", id: id(number), type: "select" },
		{ action: "change-type", id: id(number), type: "text" },
		{ action: "sorted-options", id: id(number) },
	]),
	{ action: "add-option", id: id(10), option: " New " },
	{ action: "add-option", id: id(10), option: "Colored", color: "teal" },
	{ action: "add-option", id: id(12), option: "First" },
	{ action: "remove-option", id: id(10), option: stages[0]?.id },
	{ action: "remove-option", id: id(10), option: stages[1]?.id },
].map((input) => ({ schema, ...input }))

const context = {
	authenticated: true,
	remoteVaultId: "vault",
	currentUserId: "u1",
	members: [
		{ id: "u1", label: "Ana" },
		{ id: "u2", label: "Bruno", email: "b@example.com" },
	],
	currentDeviceId: "d1",
	devices: [
		{ id: "d1", label: "Laptop" },
		{ id: "d2", label: "Phone" },
	],
}

const panelSources = [
	"",
	"---\nstatus:\nstage: []\ndue: ''\nsite: ''\nuid:\ncreated:\nedited-by: u1\n---\n",
	`---\nstatus: ${stages[1]?.id}\nsite: https://a.co\nuid: x\ncreated: 2026-01-01T00:00:00Z\nrating: 5\n---\n`,
	"---\nfoo_bar-baz: 1\nsnake__case: true\nwhen: 2026-10-11\nlink: HTTP://a.co\nmail: a@b.co\nlist: [1]\nmap: {a: 1}\nnothing:\naliases: x\ndatabase: x\nSTATUS: 1\nénd-état: a\n---\n",
	"---\nz: 1\ntags: [a]\ndue: 2026-10-11\n---\n",
]

export const inputs: Record<string, unknown[]> = {
	frontmatter: frontmatterSources.flatMap((source) =>
		frontmatterChanges.map((change) => ({ source, ...change })),
	),
	tasks: taskLines.flatMap((line) =>
		taskPatches.map((patch) => ({ line, today: "2026-10-11", patch })),
	),
	values: types.flatMap((type) => values.map((value) => ({ type, value }))),
	drafts: ["text", "number", "url", "email", "phone", "date", "select"].flatMap((type) =>
		drafts.map((draft) => ({ type, draft })),
	),
	toggles: [schema.properties[0], schema.properties[5]].flatMap((definition) =>
		[null, "", "a", [], ["a", "b"], ["b", 1]].flatMap((current) =>
			["a", "1"].map((item) => ({ definition, current, item })),
		),
	),
	schemas,
	definitions,
	actors: ["u1", "u2", "d2", "device:d1", "device:d9", "u9", ""].map((value) => ({
		context,
		value,
	})),
	panels: panelSources.flatMap((source) =>
		[[], ["tags", "status", "uid"]].map((revealed) => ({ schema, source, revealed })),
	),
}
