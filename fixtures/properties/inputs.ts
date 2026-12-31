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

const suggestionSources = [
	"---\nprojeto: a\npriority: 1\ntags: [x]\n---\n",
	"---\nPriority: 2\nstatus: b\nlist: [1, 2]\n---\n",
	"---\nstage: [a, b]\nprice: 10\nowner: u1\n---\n",
]

const rowSources = [
	"",
	"# Heading\n\nFirst **bold** line with [a link](https://a.co) and [[Note|alias]] `code`.\nSecond\n\n\n\nThird",
	"---\nstatus: x\n---\n- [ ] task one\n- [x] task two\n* item\n1. first\n2) second\n> quote\n-nospace\n",
	"---\nstatus: [\n---\nStill has a body",
	"```js\nhidden\n```\nshown\n~~~\nhidden\n~~~\n![alt](image.png)\nafter ![inline](<b c.png>) and ![[photo.JPG|200]]",
	"![[doc.pdf]] ![[pic.webp#x]]\n![[Not an image]]",
	`${"word ".repeat(60)}\n${"x".repeat(100)}`,
	`${"é".repeat(159)}ab`,
	"- [ ]\n- [ ] \n>\n*  \n[[a]] ![[b]] [[c|]] [d]() [[[e]] [x [y](z) [w]",
	"\r\nWindows\r\nlines  \r\n\r\n\r\nend\r\n",
	"text ![a\nb]( pic.png 'title') end",
]

const configYaml = (yaml: string) => `---\ntitle: x\ndatabase:\n${yaml}---\nBody\n`

const configs = [
	{ source: "" },
	{ source: "---\ntitle: x\n---\n" },
	{ source: "---\ndatabase:\n---\n" },
	{ source: "---\ndatabase: yes please\n---\n" },
	{ source: "---\ndatabase: [1]\n---\n" },
	{ source: "---\ndatabase:\n  views: [\n---\nBody" },
	{ source: "---\nother: [\n---\nBody" },
	{ source: "---\ntitle: a: b\ndatabase : 1\n---\nBody" },
	{ source: configYaml("  version: 1\n  views: []\n") },
	{ source: configYaml("  version: 2\n  views:\n    - {id: t, type: table}\n") },
	{
		source: configYaml(
			"  views:\n    - id: ' a '\n      type: table\n      group: status\n      columns: [a, a, ' ', 3, b]\n      filters:\n        - {key: a, op: is}\n        - {key: b, op: gte, value: [1, 2]}\n        - {key: c, op: is, value: null}\n      sort:\n        - {key: a}\n        - {key: b, dir: desc}\n        - {key: c, dir: sideways}\n      order: [One, Two]\n    - {id: cal, type: calendar, name: Days, date: due, cover: art}\n",
		),
	},
	{
		source: configYaml(
			"  views:\n    - {id: table, type: table, order: [A, B]}\n    - {id: table-2, type: board, order: [B, A]}\n  templates:\n    - {id: t, name: T, properties: {a: 1, b: [x]}, body: 'Hello'}\n    - {id: u, name: U}\n",
		),
		rename: ["A", "C"],
		add: "table",
	},
	{ source: configYaml("  views:\n    - {id: board, type: board}\n"), add: "calendar" },
]

const months = [
	{ year: 2026, month: 2, weekStartsOn: 1 },
	{ year: 2026, month: 2, weekStartsOn: 0 },
	{ year: 2024, month: 2, weekStartsOn: 1 },
	{ year: 2026, month: 10, weekStartsOn: 1 },
	{ year: 2027, month: 8, weekStartsOn: 0 },
	{ year: 1999, month: 12, weekStartsOn: 1 },
]

const paths = [
	{ path: "Work/Projects/Projects.md", folder: "Work/Projects" },
	{ path: "Work/Projects/A.b.MD", folder: "Work/Projects" },
	{ path: "Work/Projects/Deep/A.md", folder: "Work/Projects" },
	{ path: "Work/Projects/image.png", folder: "Work/Projects" },
	{ path: "Projects.md", folder: "Projects" },
	{ path: "Work/Projects.md", folder: "Work" },
	{ path: "Work/projects/Projects.md", folder: "Work/projects" },
]

function createRandom(seed: number): (limit: number) => number {
	let state = seed
	return (limit) => {
		state = (state * 1_103_515_245 + 12_345) % 2_147_483_648
		return Math.floor((state / 2_147_483_648) * limit)
	}
}

function createRows(count: number) {
	const random = createRandom(7)
	const pick = <T>(items: readonly T[]): T => items[random(items.length)] as T
	const stageIds = [11, 12, 13, 14].map((number) => option(number, "", "").id)
	const lines: Record<string, () => string> = {
		status: () => pick([...stages.map((stage) => stage.id), "gone", '""', "null"]),
		stage: () => pick([`[${pick(stageIds)}, ${pick(stageIds)}]`, pick(stageIds), "[]", "[gone]"]),
		due: () =>
			pick([
				`2026-10-${10 + random(20)}`,
				`2026-10-${10 + random(20)}`,
				"2026-10-11T01:30:00Z",
				"2026-10-11T23:30:00.000Z",
				"2026-10-11T12:00:00+09:00",
				"2026-99-99",
				"soon",
				"''",
			]),
		points: () => pick(["1", "2", "2.5", "10", "-3", "'7'", "many", "0", "null"]),
		done: () => pick(["true", "false", "'true'", "yes", "null"]),
		owner: () => pick(["u1", "[u2, u1]", "[U1]", "device:d1", "[]"]),
		created: () => pick(["2026-10-01T02:00:00.000Z", "2026-10-02T12:00:00.000Z"]),
		team: () => pick(["Red", "red", "Blue 10", "Blue 9", "' red '", "Ágata", "[Red, Blue 9]"]),
		tags: () => pick(["[a, b]", "[b]", "a", "[]"]),
		score: () => pick(["1", "12", "3.5"]),
	}
	return Array.from({ length: count }, (_, index) => {
		const properties = Object.entries(lines)
			.filter(() => random(4) > 0)
			.map(([key, line]) => `${key}: ${line()}\n`)
			.join("")
		const name = pick(["Note", "note", "Ação", "Zebra", "Item"])
		return {
			path: `Work/${name} ${index}.md`,
			source: `---\n${properties}---\n${pick(["Body about launch", "Reunião", "# Only a heading", ""])}\n`,
			mtime: 1_790_000_000_000 + random(5) * 1000,
		}
	})
}

const queryViews = [
	"{id: v1, type: table}",
	"{id: v2, type: table, columns: [due, missing, status], sort: [{key: $title, dir: desc}]}",
	"{id: v3, type: board, group: status, sort: [{key: due, dir: asc}]}",
	"{id: v4, type: board, group: stage, sort: [{key: status, dir: desc}, {key: points, dir: asc}]}",
	"{id: v5, type: board, group: done, sort: [{key: done, dir: desc}]}",
	"{id: v6, type: board, group: team, sort: [{key: team, dir: asc}]}",
	"{id: v7, type: board, group: due, sort: [{key: due, dir: desc}]}",
	"{id: v8, type: board, group: points}",
	"{id: v9, type: board, group: owner, sort: [{key: $edited, dir: desc}]}",
	"{id: v10, type: board, group: $title}",
	"{id: v11, type: calendar, date: due}",
	"{id: v12, type: calendar, date: created, sort: [{key: stage, dir: asc}]}",
	"{id: v13, type: calendar}",
	"{id: v14, type: table, order: [Zebra 9, Note 3, Item 1, Note 7]}",
	"{id: v15, type: board, group: created}",
	"{id: v16, type: board, group: tags}",
	...[
		"{key: owner, op: is, value: $me}",
		"{key: owner, op: is_not, value: $me}",
		"{key: owner, op: is, value: [$me, u2]}",
		"{key: due, op: is, value: $today}",
		"{key: due, op: gt, value: $today}",
		"{key: due, op: gte, value: '2026-10-11T23:30:00.000Z'}",
		"{key: due, op: lt, value: '2026-10-20'}",
		"{key: due, op: lte, value: nonsense}",
		"{key: due, op: is_empty}",
		"{key: due, op: is_not_empty}",
		"{key: points, op: gte, value: 2}",
		"{key: points, op: lt, value: '2.5'}",
		"{key: points, op: is, value: 7}",
		"{key: points, op: is_not, value: [1, 2]}",
		"{key: points, op: contains, value: 1}",
		"{key: points, op: is_empty}",
		"{key: done, op: is, value: true}",
		"{key: done, op: is, value: false}",
		"{key: done, op: is}",
		`{key: status, op: is, value: ${stages[1]?.id}}`,
		`{key: status, op: is_not, value: [${stages[1]?.id}, gone]}`,
		`{key: stage, op: is, value: [${option(11, "", "").id}]}`,
		"{key: team, op: is, value: RED}",
		"{key: team, op: contains, value: 'blue'}",
		"{key: team, op: contains, value: [blue, '9']}",
		"{key: team, op: not_contains, value: [e, g]}",
		"{key: team, op: not_contains}",
		"{key: team, op: gt, value: blue 9}",
		"{key: $title, op: contains, value: NOTE}",
		"{key: $title, op: gt, value: note 5}",
		"{key: $edited, op: gt, value: 1790000002000}",
		"{key: $nothing, op: is_empty}",
		"{key: created, op: is, value: '2026-10-01'}",
		"{key: tags, op: is, value: B}",
		"{key: unused, op: is_empty}",
		"{key: created, op: is, value: x}, {key: team, op: is, value: Red}, {key: points, op: is, value: 2}",
	].map((filters, index) => `{id: f${index}, type: table, group: team, filters: [${filters}]}`),
]

const queryConfig = configYaml(
	`  views:\n${queryViews.map((view) => `    - ${view}\n`).join("")}  templates:\n    - {id: t, name: T, properties: {priority: high}}\n`,
)

const query = {
	schema,
	rows: createRows(60),
	config: queryConfig,
	context: { currentUserId: "u1", today: "2026-10-11" },
	timeZone: "America/Sao_Paulo",
	searches: ["", "note", "REUNIÃO", "launch 1", "u2 device", "  red   blue", "nothing here"],
}

const sharedPreset = {
	name: "Shared",
	properties: [
		{ key: "STATUS", name: "Any", type: "select", options: [{ label: "ALPHA", color: "red" }] },
		{ key: "kind", name: "Kind", type: "select", multiple: true, options: [{ label: "New", color: "teal" }] },
		{ key: "author", name: "Writer", type: "person" },
		{ key: 5, name: "Broken", type: "text" },
	],
	views: [
		{ type: "table", name: "One", group: "STATUS", filters: [{ key: "STATUS", op: "is_empty" }] },
		{ type: "table", name: "Two", columns: ["kind", "author"], sort: [{ key: "kind", dir: "desc" }] },
		{ type: "timeline", name: "Later" },
	],
	samples: [
		{ title: "One", values: { STATUS: "alpha", kind: "new", author: "Ana" }, body: "Text\n" },
		{ title: "Two", values: { STATUS: "unknown", kind: "NEW" } },
	],
	rowTemplates: [{ name: "Default", properties: { STATUS: "x", other: 1 }, body: "Body" }],
}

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
	suggestions: ["", "pr", "Priority", "st", "tts", "zzz", "owner"].map((query) => ({
		schema,
		sources: suggestionSources,
		query,
	})),
	rows: rowSources.map((source) => ({ path: "Work/A note.md", source })),
	paths,
	months,
	configs,
	queries: [
		query,
		{
			...query,
			rows: createRows(12),
			context: { ...query.context, currentUserId: null },
			timeZone: "Asia/Tokyo",
		},
		{ ...query, rows: [] },
	],
	presets: [
		...["empty", "projects", "meetings", "reading", "contacts"].map((preset) => ({
			id: preset,
			schema: { version: 1, properties: [] },
		})),
		{ json: sharedPreset, schema },
		{ json: { name: "No views", properties: [] }, schema },
		{ json: [], schema },
	],
}
