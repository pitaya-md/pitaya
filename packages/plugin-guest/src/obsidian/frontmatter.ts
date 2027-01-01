import { parse, stringify } from "yaml"

export function parseYaml(text: string): unknown {
	return parse(text)
}

export function stringifyYaml(value: unknown): string {
	return stringify(value, { lineWidth: 0 })
}

const frontmatterPattern = /^---[ \t]*\r?\n(?:([\s\S]*?)\r?\n)?---[ \t]*(?:\r?\n|$)/

export function getFrontMatterInfo(content: string): {
	exists: boolean
	frontmatter: string
	from: number
	to: number
	contentStart: number
} {
	const match = frontmatterPattern.exec(content)
	if (!match) return { exists: false, frontmatter: "", from: 0, to: 0, contentStart: 0 }
	const frontmatter = match[1] ?? ""
	const from = content.indexOf("\n") + 1
	return {
		exists: true,
		frontmatter,
		from,
		to: from + frontmatter.length,
		contentStart: match[0].length,
	}
}

export function frontmatterText(yaml: string): string {
	return `---\n${yaml.endsWith("\n") ? yaml : `${yaml}\n`}---\n`
}
