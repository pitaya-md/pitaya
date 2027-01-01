// The inputs of the recorded files.
export interface Inputs {
	outlines: { body: string; lines: number[] }[]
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
}
