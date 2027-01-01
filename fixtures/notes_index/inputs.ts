// The inputs of the recorded files.
export type Notes = Record<string, string>

export interface Inputs {
	outlines: { body: string; lines: number[] }[]
	tasks: { notes: Notes; today: string }[]
	locate: { content: string; line: number; raw: string }[]
	bookmarks: { document: unknown }[]
}

const tasks = {
	"Work/Plan.md":
		"- [ ] b late 📅 2026-10-01\n- [ ] a late 📅 2026-10-01 10:00\n- [ ] older 📅 2026-09-01\n- [ ] now 📅 2026-10-05\n- [ ] Now early 📅 2026-10-05 08:00\n",
	"Home.md":
		"- [ ] éclair\n- [ ] Zebra\n- [ ] apple\n- [ ] eclipse\n- [x] finished ✅ 2026-10-05\n- [x] before ✅ 2026-10-04\n- [x] undated\n- [ ] later 📅 2026-11-01\n- [ ] soon 📅 2026-10-06 23:00\n- [ ] sooner 📅 2026-10-06 09:00\n",
	".pitaya/inbox.md": "- [ ] inbox today 📅 2026-10-05 07:00\n- [ ] Inbox undated\n",
}

export const inputs: Inputs = {
	outlines: [
		{
			body: "# One\ntext\n## Two ##\n```\n# no\n```\n### *Three* `x` #\n#nospace\n####### seven\n",
			lines: [0, 1, 2, 5, 6, 9],
		},
		{ body: "intro\n\n# After\n", lines: [0, 1, 2] },
		{ body: "#\n# \n## #hash heading\n# C#\n", lines: [0, 3] },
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
