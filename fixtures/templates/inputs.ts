// The inputs of the recorded files. Every time is in UTC.
import type { TemplateBundleData } from "../../packages/core/src/templates"

export interface TemplateInput {
	name: string
	targetFolderPattern: string
	fileNamePattern: string
	customPlaceholders?: Record<string, string>
	body: string
}

export interface Inputs {
	renders: { source: string; custom?: Record<string, string> }[]
	dates: { now: string; pattern: string }[]
	menus: { custom?: Record<string, string>; labels: string[]; names: string[] }[]
	customValues: { expression: string }[]
	segments: { source: string }[]
	manifests: { document: unknown }[]
	groups: { query: string; recent: boolean; team: boolean; templates: object[] }[]
	outlines: { source: string }[]
	previews: {
		template: TemplateInput
		request: { noteTitle?: string; targetFolder?: string; fileName?: string }
	}[]
	dailyNotes: { now: string; title: string }[]
	noteBundles: { bundle: TemplateBundleData }[]
}

const custom = {
	Meeting: 'note.title | upper | default("none")',
	Greeting: "Hi {{ vault.name }}, {{ Meeting }}",
	Loop: "Other",
	Other: "Loop",
	Again: "{{ Again }}",
}

const sources = [
	"plain text { } {{ }",
	"# {{ note.title }}\n\n{{date.today}} {{ date.year }}-{{ date.month }}-{{ date.day }} w{{ date.week }}",
	"{{ now }}",
	"{{ note.fileName }} {{ note.folder }} {{ vault.name }} {{ vault.path }} {{ template.name }}",
	"{{ unknown }}|{{ unknown | default(\"-\") }}|{{ unknown | default }}",
	'{{ now | date("dd/MM/yyyy HH:mm") }} {{ now | date }} {{ now | date(yyyy) }}',
	"{{ note.title | slug }} {{ note.title | lower }} {{ note.title | upper }} {{ note.title | title }}",
	'{{ note.title | replace("Ação", "x") | trim }} {{ note.title|replace(" ","_") }}',
	"{{ note.title | replace('a,b', \"it's\") }} {{ note.title | default('a | b') }}",
	'{{ unknown | default("say \\"hi\\"\\n\\tthere") }}',
	"{{{ note.title }}} {{ note.title }}}} {{ {{ note.title }} }}",
	"{{ note.title\n| lower }}",
	"{{}} {{note.title}}{{note.title}}",
	"{{ Meeting }} {{ Greeting }}",
	"{{ Loop }}",
	"{{ Again }}",
	"{{ note.title | shout }}",
	"{{ note.title | bad filter }}",
	"{{ note.title | slug( }}",
	"{{ note.title | date }}",
	"{{ | lower }}",
	"{{   }}",
	"{{ note.title | | lower }}",
	'{{ now | date("yy M d H m s ss w ww [at] h") }}',
	"{{ vault.name | title | slug }}",
]

const template = (id: string, extra: object = {}) => ({
	id,
	name: `Template ${id}`,
	bodyPath: `${id}.md`,
	createdAt: "2026-10-01T00:00:00.000Z",
	updatedAt: "2026-10-01T00:00:00.000Z",
	...extra,
})

const listed = [
	template("a", { name: "Plan", lastUsedAt: "2026-10-01T00:00:00.000Z" }),
	template("b", { name: "Week plan" }),
	template("c", { name: "Meeting", lastUsedAt: "2026-10-03T00:00:00.000Z" }),
	template("d", {
		name: "Team plan",
		source: "team",
		remote: { id: "d", version: 1, group: "Design" },
		lastUsedAt: "2026-10-02T00:00:00.000Z",
	}),
	template("e", { name: "Retro", source: "team", remote: { id: "e", version: 1 } }),
]

const meeting: TemplateInput = {
	name: "Meeting note",
	targetFolderPattern: "Meetings/{{ date.year }}",
	fileNamePattern: "{{ date.today }} {{ note.title | slug }}",
	body: "---\nfolder: {{ note.folder }}\n---\n# {{ note.title }}\n{{ note.fileName }}\n",
}

function noteBundle(fields: string): Inputs["noteBundles"][number] {
	const files = [
		{ path: "template.json", content: fields },
		{ path: "template.md", content: "---\nstatus: open\n---\n# {{ note.title }}\n" },
	]
	return { bundle: { format: 1, kind: "note", files } }
}

export const inputs: Inputs = {
	renders: sources.map((source) => (/Loop|Again|Meeting/.test(source) ? { source, custom } : { source })),
	dates: [
		{ now: "2026-10-05T09:07:03.000Z", pattern: "yyyy yy MM M dd d HH H mm m ss s ww w" },
		{ now: "2027-01-01T00:00:00.000Z", pattern: "yyyy-'W'ww" },
		{ now: "2024-12-30T23:59:59.000Z", pattern: "ww/yyyy MMMM ddd yyy" },
		{ now: "2026-10-05T09:07:03.000Z", pattern: "Weekday of summer, Ação" },
		{ now: "2026-10-05T09:07:03.000Z", pattern: "" },
	],
	menus: [
		{
			custom,
			labels: [
				"date.today",
				'now|date("HH:mm")',
				"now  |  date(\"HH:mm\")",
				"now",
				"note.fileName",
				"template.name",
				"note.title | slug",
				"Meeting",
			],
			names: ["Meeting", "a-b_1", "1a", "a b", "now", "date.today", "", "ç"],
		},
		{ labels: [], names: [] },
	],
	customValues: [
		'now | date("dd/MM")',
		"now | date",
		'date.today | date("yyyy") | default("x")',
		'now | date("HH:mm")',
		"now | date('hh h')",
		"now",
		"now | lower",
		"note.title",
		"note.title | slug",
		'note.folder | upper | default("Home \\"x\\"")',
		"vault.name | title",
		"vault.name | trim",
		"note.title | lower | upper",
		"note.fileName",
		'vault.name | default("a") | lower',
		"",
		"note.title | (",
	].map((expression) => ({ expression })),
	segments: [
		"",
		"text only",
		"{{ note.title }}",
		"a {{now|date('x')}} b{{ vault.name   |  lower }}",
		"{{ date.today }} {{ note.title | slug }}",
		"{{ date.today }}-{{ note.title }}",
		" {{ a }}  {{ b }} ",
		"{{ broken",
	].map((source) => ({ source })),
	manifests: [
		{ version: 1, templates: [] },
		{ version: 1, templates: [template("a"), template("b")] },
		{
			version: 1,
			templates: [
				template("a", {
					description: "What it is for",
					bodyPath: "./sub\\a.md",
					targetFolderPattern: "x/{{ date.year }}",
					fileNamePattern: "",
					customPlaceholders: { z: "now", a: "vault.name" },
					askName: false,
					source: "market",
					remote: { id: "r", version: 3, sharedBy: "Ada", group: "Team" },
					lastUsedAt: "2026-10-02T00:00:00.000Z",
				}),
				template("b", { askName: "yes" }),
			],
		},
		{ version: 2, templates: [] },
		{ templates: [] },
		{ version: 1 },
		{ version: 1, templates: [template("a"), template("a")] },
		{ version: 1, templates: [template("a", { name: " " })] },
		{ version: 1, templates: [template("a", { bodyPath: "../a.md" })] },
		{ version: 1, templates: [template("a", { bodyPath: "/a.md" })] },
		{ version: 1, templates: [template("a", { bodyPath: "C:\\a.md" })] },
		{ version: 1, templates: [template("a", { bodyPath: "." })] },
		{ version: 1, templates: [template("a", { source: "cloud" })] },
		{ version: 1, templates: [template("a", { remote: { id: "r" } })] },
		{ version: 1, templates: [template("a", { customPlaceholders: { " ": "now" } })] },
		{ version: 1, templates: [template("a", { customPlaceholders: { a: 1 } })] },
		{ version: 1, templates: [template("a", { description: 1 })] },
		{ version: 1, templates: [{ id: "a", name: "A", bodyPath: "a.md" }] },
		[],
		null,
	].map((document) => ({ document })),
	groups: [
		{ query: "", recent: true, team: true },
		{ query: "", recent: false, team: true },
		{ query: "", recent: true, team: false },
		{ query: " PLAN ", recent: true, team: true },
		{ query: "nothing", recent: true, team: true },
	].map((query) => ({ ...query, templates: listed })),
	outlines: [
		"# One\n\ntext\n## Two ##\n```\n# no\n```\n### Three\n",
		"---\ntitle: x\nowner: [a]\n---\nintro\n# Only\n",
		"---\ntitle: x\n---\nno headings\n",
		"nothing\n",
	].map((source) => ({ source })),
	previews: [
		{ template: meeting, request: { noteTitle: "Kick off Ação" } },
		{ template: meeting, request: {} },
		{ template: meeting, request: { noteTitle: "  ", targetFolder: "Other/", fileName: "x.md" } },
		{ template: { ...meeting, fileNamePattern: "" }, request: { noteTitle: "Big Plan!" } },
		{ template: { ...meeting, fileNamePattern: "{{ x }}" }, request: { noteTitle: "???" } },
		{ template: { ...meeting, targetFolderPattern: "/abs" }, request: {} },
		{ template: { ...meeting, targetFolderPattern: "a/../b" }, request: {} },
		{ template: { ...meeting, targetFolderPattern: "a:b" }, request: {} },
		{ template: { ...meeting, targetFolderPattern: "a\\b//c/" }, request: {} },
		{ template: meeting, request: { fileName: "a/b" } },
		{ template: meeting, request: { fileName: ".md" } },
		{ template: meeting, request: { fileName: "UP.MD" } },
		{ template: { ...meeting, body: "{{ note.title | nope }}" }, request: {} },
	],
	dailyNotes: [{ now: "2026-10-05T09:07:03.000Z", title: "2026-10-05" }],
	noteBundles: [
		noteBundle(
			JSON.stringify({
				name: "Meeting",
				description: "Every week",
				targetFolderPattern: "Meetings/{{ date.year }}",
				fileNamePattern: "{{ note.title | slug }}",
				askName: false,
				customPlaceholders: { Project: "vault.name", Again: 'note.title | default("Ação")' },
			}),
		),
		noteBundle('{ "name": " Only a name " }'),
		noteBundle('{ "name": "A", "description": 1, "askName": "no", "fileNamePattern": null }'),
		noteBundle('{ "name": "A", "customPlaceholders": { "a": 1 } }'),
		noteBundle('{ "name": "A", "customPlaceholders": { " ": "now" } }'),
		noteBundle('{ "name": " " }'),
		noteBundle("not JSON"),
		{ bundle: { format: 1, kind: "note", files: [] } },
	],
}
