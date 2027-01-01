// The inputs of the recorded files.
export interface Inputs {
	outlines: { body: string; lines: number[] }[]
	bookmarks: { document: unknown }[]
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
