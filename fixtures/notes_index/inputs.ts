// The inputs of the recorded files.
export type Notes = Record<string, string>

export interface Inputs {
	resolve: { files: string[]; targets: string[] }[]
	notes: { content: string }[]
	outlines: { body: string; lines: number[] }[]
	backlinks: { notes: Notes; targets: string[] }[]
	tags: { notes: Notes }[]
	tasks: { notes: Notes; today: string }[]
	locate: { content: string; line: number; raw: string }[]
	bookmarks: { document: unknown }[]
}

const files = [
	"Plan.md",
	"Work/Plan.md",
	"Work/2026/Plan.md",
	"Archive/Work/Log.md",
	"Zoo/Work/Log.md",
	"Ação.md",
	"notes/Ação.md",
	"b/Same.md",
	"a/Same.md",
	"é/Same.md",
	"With space.md",
	"dotted.name.md",
	"image.png",
	"image.png.md",
	"folder/only.pdf",
	"README",
	"UPPER.MD",
	"C#.md",
	"deep/er/est/Leaf.md",
]

const targets = [
	"Plan",
	"plan",
	"PLAN.md",
	"Plan.MD",
	"Work/Plan",
	"work/plan.md",
	"2026/Plan",
	"Work/Log",
	"Log",
	"/Plan",
	"./Work/Plan",
	"../Plan",
	"//Plan",
	"Work\\Plan",
	"Missing/Plan",
	"Missing",
	"Ação",
	"Ac\u0327a\u0303o",
	"AÇÃO",
	"Same",
	"b/Same",
	"é/Same",
	" With space ",
	"With  space",
	"dotted.name",
	"dotted",
	"image.png",
	"only.pdf",
	"folder/only.pdf",
	"README",
	"upper",
	"Upper.md",
	"C#",
	"Plan#Heading",
	"Plan#^block",
	"#Heading",
	"",
	" ",
	".md",
	"/",
	"est/Leaf",
	"er/est/Leaf",
	"er/Leaf",
	"Work/",
]

const notes = [
	"",
	"no links\n",
	"[[Plan]] and [[Work/Plan.md|the plan]] ![[image.png]]\n",
	"[[Plan#Part|a]] [[Plan#^id]] [[Plan^id]] [[#Own]] [[]] [[ ]] [[ spaced | alias ]]\n",
	"@[[Ada]] [[Ada]] `[[Code]]` text\n",
	"```\n[[Fenced]] #no\n- [ ] no\n```\n[[After]] #yes\n",
	"~~~md\n```\n[[In]]\n~~~\n[[Out]]\n",
	"| a | b |\n|---|---|\n| [[Plan\\|x]] | [[Log]] |\n",
	"[[Broken\n]] [[Two|a|b]] [[A]]]] [[[B]]]\n",
	`${"long ".repeat(20)}[[Plan]] ${"tail ".repeat(3)}\n`,
	'---\ntags: [Work, "a/b", 2026]\naliases: [One, Two]\n---\n# T\n#Work #work/deep #1 #a-b_c/ x#no\n',
	"---\ntags: single\naliases: One\n---\n[[Plan]] #tag\n",
	"---\ntags:\n  - x\nbroken: [\n---\n#tag [[Plan]]\n",
	"---\nup: '[[Parent]]'\n---\n\n[[Child]]\n",
	"\\#escaped #emoji🎉 #ação (#par) #a#b `#code` https://x.org/#frag\n",
	"- [ ] Plain\n- [x] Done ✅ 2026-10-01\n* [X] Upper\n1. [ ] One 📅 2026-10-05\n",
	"- [ ] All 📅 2026-10-05 09:30 ⏰ 2026-10-04 08:00 🔁 every 2 weeks when done ^id\n",
	"- [ ] Same day ⏰ 2026-10-05 08:00 📅 2026-10-05\n- [ ] Month 🔁 every month on the 3rd\n",
	"> - [ ] Quoted\n  - [ ] Nested\n- [ ]\n- [ ] \n- [y] Other\n- [ ] 📅 2026-10-05\n",
	"- [ ] Bad 📅 2026-02-30\n- [ ] Bad time 📅 2026-10-05 25:00\n- [ ] Two 📅 2026-10-05 📅 2026-10-06\n",
	"---\na: 1\n---\n- [ ] After frontmatter #tag [[Plan]]\n",
	"- [ ] Windows\r\n- [x] Lines [[Plan]]\r\n",
]

const tasks = {
	"Work/Plan.md":
		"- [ ] b late 📅 2026-10-01\n- [ ] a late 📅 2026-10-01 10:00\n- [ ] older 📅 2026-09-01\n- [ ] now 📅 2026-10-05\n- [ ] Now early 📅 2026-10-05 08:00\n",
	"Home.md":
		"- [ ] éclair\n- [ ] Zebra\n- [ ] apple\n- [ ] eclipse\n- [x] finished ✅ 2026-10-05\n- [x] before ✅ 2026-10-04\n- [x] undated\n- [ ] later 📅 2026-11-01\n- [ ] soon 📅 2026-10-06 23:00\n- [ ] sooner 📅 2026-10-06 09:00\n",
	".pitaya/inbox.md": "- [ ] inbox today 📅 2026-10-05 07:00\n- [ ] Inbox undated\n",
}

export const inputs: Inputs = {
	resolve: [
		{ files, targets },
		{ files: ["Note.md", "note.md", "x/NOTE.md"], targets: ["note", "Note", "x/note"] },
		{ files: ["bb/N.md", "a/b/N.md", "zz/N.md"], targets: ["N", "b/N", "c/N"] },
	],
	notes: notes.map((content) => ({ content })),
	outlines: [
		{
			body: "# One\ntext\n## Two ##\n```\n# no\n```\n### *Three* `x` #\n#nospace\n####### seven\n",
			lines: [0, 1, 2, 5, 6, 9],
		},
		{ body: "intro\n\n# After\n", lines: [0, 1, 2] },
		{ body: "#\n# \n## #hash heading\n# C#\n", lines: [0, 3] },
	],
	backlinks: [
		{
			notes: {
				"Plan.md": "[[Log]] [[Plan]]\n",
				"Work/Plan.md": "[[Work/Plan]]\n[[plan]]\n",
				"Work/Log.md": "[[Plan]]\n\n[[Work/Plan]] [[Work/Plan|again]]\n",
				"álbum.md": "[[Plan]]\n",
				"Zed.md": "---\na: 1\n---\n[[Plan]]\n",
				"zed/a.md": "[[Log]]\n",
				"Apple.md": "[[log]] [[Missing]]\n",
			},
			targets: ["Plan.md", "Work/Plan.md", "Work/Log.md", "Zed.md"],
		},
	],
	tags: [
		{
			notes: {
				"a.md": "#work/project/x #work #home\n",
				"b.md": "---\ntags: [Work/Project]\n---\n#zebra #ábaco\n",
				"c.md": "#work/other #apple #Zebra\n",
				"d.md": "#deep/only/leaf\n",
			},
		},
	],
	tasks: [{ notes: tasks, today: "2026-10-05" }],
	locate: [
		{ content: "- [ ] a\n- [ ] b\n", line: 1, raw: "- [ ] b" },
		{ content: "x\n- [ ] b\ny\n- [ ] b\n", line: 4, raw: "- [ ] b" },
		{ content: "- [x] b ✅ 2026-10-01\n- [ ] c\n", line: 5, raw: "- [ ] b 📅 2026-10-01" },
		{ content: "- [ ] b now\n", line: 0, raw: "- [ ] b" },
		{ content: "- [ ] c\n- [x] c\n", line: 0, raw: "- [x] c" },
	],
	bookmarks: [
		{ document: { version: 1, items: [{ path: "Work/Plan.md", addedAt: 5 }] } },
		{ document: ["Plan.md", "Plan.md", "./Work/Log.md", "a.txt", "../out.md", 7, "", " b.md "] },
		{
			document: {
				items: [
					"one.md",
					{ path: "two.md" },
					{ path: "three.md", addedAt: "x" },
					{ path: "four.md", addedAt: 1.5 },
					{ path: "a//b.md", addedAt: 1 },
					{ path: "a\\c.md", addedAt: 1 },
					{ path: ".pitaya/inbox.md", addedAt: 1 },
					{ path: "a/../b.md", addedAt: 1 },
					{ path: "/etc/x.md", addedAt: 1 },
					{ path: "C:/x.md", addedAt: 1 },
					{ path: "Ac\u0327a\u0303o.md", addedAt: 2 },
					{ path: "UP.MD", addedAt: 3 },
					null,
				],
			},
		},
		{ document: null },
		{ document: { items: {} } },
		{ document: "text" },
	],
}
