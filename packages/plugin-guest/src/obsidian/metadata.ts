import { parse, stringify } from "yaml"
import type { HostClient } from "../client"
import { reportMissing } from "../missing"
import { Events } from "./component"
import { joinPath, normalizePath, parentPath } from "./paths"
import type { TFile, Vault } from "./vault"

interface Loc {
	line: number
	col: number
	offset: number
}

interface Pos {
	start: Loc
	end: Loc
}

interface Reference {
	link: string
	original: string
	displayText?: string
}

export interface CachedMetadata {
	links?: (Reference & { position: Pos })[]
	embeds?: (Reference & { position: Pos })[]
	tags?: { tag: string; position: Pos }[]
	headings?: { heading: string; level: number; position: Pos }[]
	sections?: { type: string; id?: string; position: Pos }[]
	listItems?: { id?: string; parent: number; task?: string; position: Pos }[]
	frontmatter?: Record<string, unknown>
	frontmatterPosition?: Pos
	frontmatterLinks?: (Reference & { key: string })[]
	blocks?: Record<string, { id: string; position: Pos }>
	footnotes?: { id: string; position: Pos }[]
}

interface LinkSuggestion {
	file: TFile | null
	path: string
	alias?: string
}

type LinkReference = Reference & { position?: Pos; key?: string }

/** The links to one file, by the path of the note that holds them. */
class Backlinks {
	constructor(readonly data: Map<string, LinkReference[]>) {}

	keys(): string[] {
		return [...this.data.keys()]
	}

	get(path: string): LinkReference[] | null {
		return this.data.get(path) ?? null
	}

	count(): number {
		return [...this.data.values()].reduce((total, links) => total + links.length, 0)
	}
}

type LinkCounts = Record<string, Record<string, number>>

export class MetadataCache extends Events {
	readonly $client: HostClient
	readonly $vault: Vault
	/** Undocumented. The host reads a note when a plugin asks for it, so nothing is ever pending. */
	readonly initialized = true
	readonly $caches = new Map<string, CachedMetadata | null>()
	$links: { resolved: LinkCounts; unresolved: LinkCounts } | null = null

	constructor(client: HostClient, vault: Vault) {
		super()
		this.$client = client
		this.$vault = vault
	}

	get resolvedLinks(): LinkCounts {
		return this.$readLinks().resolved
	}

	get unresolvedLinks(): LinkCounts {
		return this.$readLinks().unresolved
	}

	getFileCache(file: TFile): CachedMetadata | null {
		return this.getCache(file.path)
	}

	getCachedFiles(): string[] {
		return this.$vault.getMarkdownFiles().map((file) => file.path)
	}

	getCache(path: string): CachedMetadata | null {
		let cache = this.$caches.get(path)
		if (cache === undefined) {
			cache = this.$client.query<CachedMetadata | null>({ type: "metadata.file", path })
			this.$caches.set(path, cache)
		}
		return cache
	}

	/** Undocumented, but widely used to list every tag with its count. */
	getTags(): Record<string, number> {
		return this.$client.query({ type: "metadata.tags" })
	}

	getFirstLinkpathDest(linkpath: string, sourcePath: string): TFile | null {
		const target = normalizePath(linkpath)
		if (target === "/") return this.$vault.getFileByPath(sourcePath)
		const found = this.$client.ask<string | null>({
			type: "link.target",
			link: linkpath,
			source: normalizePath(sourcePath),
		})
		if (found) return this.$vault.getFileByPath(found)
		// The index of the host follows a moment after a file that the plugin made.
		const names = /\.[^/.]+$/.test(target) ? [target, `${target}.md`] : [`${target}.md`]
		const folder = parentPath(sourcePath)
		for (const name of names) {
			const direct =
				this.$vault.getFileByPath(name) ?? this.$vault.getFileByPath(joinPath(folder, name))
			if (direct) return direct
		}
		const suffixes = names.map((name) => `/${name}`.toLowerCase())
		let best: TFile | null = null
		for (const file of this.$vault.getFiles()) {
			const path = `/${file.path}`.toLowerCase()
			if (!suffixes.some((suffix) => path.endsWith(suffix))) continue
			if (!best || file.path.length < best.path.length) best = file
		}
		return best
	}

	/** Undocumented. */
	getBacklinksForFile(file: TFile): Backlinks {
		const sources = Object.entries(this.resolvedLinks).filter(([, links]) => file.path in links)
		return new Backlinks(
			new Map(sources.map(([source]) => [source, this.$linksBetween(source, file)])),
		)
	}

	$linksBetween(source: string, file: TFile): LinkReference[] {
		const { links = [], embeds = [], frontmatterLinks = [] } = this.getCache(source) ?? {}
		return [...links, ...embeds, ...frontmatterLinks].filter((reference) => {
			const [linkpath = ""] = reference.link.split("#")
			return this.getFirstLinkpathDest(linkpath, source)?.path === file.path
		})
	}

	/** Undocumented. Every file, every alias of a note, and every link to a note that does not exist. */
	getLinkSuggestions(): LinkSuggestion[] {
		const suggestions: LinkSuggestion[] = []
		for (const file of this.$vault.getFiles()) {
			const path = file.extension === "md" ? file.path.slice(0, -3) : file.path
			suggestions.push({ file, path })
			if (file.extension !== "md") continue
			const aliases = parseFrontMatterAliases(this.getCache(file.path)?.frontmatter)
			for (const alias of aliases ?? []) suggestions.push({ file, path, alias })
		}
		const missing = new Set(Object.values(this.unresolvedLinks).flatMap(Object.keys))
		for (const path of missing) suggestions.push({ file: null, path })
		return suggestions
	}

	fileToLinktext(file: TFile, _sourcePath: string, omitExtension = true): string {
		const known = this.$client.ask<string | null>({ type: "link.text", path: file.path })
		if (known) return file.extension === "md" && !omitExtension ? `${known}.md` : known
		const unique = this.$vault.getFiles().filter((other) => other.name === file.name).length === 1
		const text = unique ? file.name : file.path
		return omitExtension && file.extension === "md" ? text.slice(0, -3) : text
	}

	$invalidate(path: string): void {
		const previous = this.$caches.get(path) ?? null
		this.$caches.delete(path)
		this.$links = null
		const file = this.$vault.getFileByPath(path)
		if (!file) {
			this.trigger("deleted", { path }, previous)
			return
		}
		this.$vault
			.cachedRead(file)
			.then((text) => {
				this.trigger("changed", file, text, this.getFileCache(file) ?? {})
				this.trigger("resolve", file)
				this.trigger("resolved")
			})
			.catch((error: Error) => reportMissing(`metadata refresh of ${path}: ${error.message}`))
	}

	$readLinks(): { resolved: LinkCounts; unresolved: LinkCounts } {
		this.$links ??= this.$client.query({ type: "metadata.links" })
		return this.$links as { resolved: LinkCounts; unresolved: LinkCounts }
	}
}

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

export function parseFrontMatterEntry(
	frontmatter: Record<string, unknown> | null | undefined,
	key: string | RegExp,
): unknown {
	if (!frontmatter) return null
	const name = Object.keys(frontmatter).find((candidate) =>
		typeof key === "string" ? candidate.toLowerCase() === key.toLowerCase() : key.test(candidate),
	)
	return name === undefined ? null : (frontmatter[name] ?? null)
}

export function parseFrontMatterStringArray(
	frontmatter: Record<string, unknown> | null | undefined,
	key: string | RegExp,
): string[] | null {
	const value = parseFrontMatterEntry(frontmatter, key)
	if (value === null) return null
	const items = Array.isArray(value) ? value : `${value}`.split(/[,\n]/)
	const strings = items.map((item) => `${item}`.trim()).filter(Boolean)
	return strings.length > 0 ? strings : null
}

export function parseFrontMatterAliases(
	frontmatter: Record<string, unknown> | null | undefined,
): string[] | null {
	return parseFrontMatterStringArray(frontmatter, /^alias(es)?$/i)
}

export function parseFrontMatterTags(
	frontmatter: Record<string, unknown> | null | undefined,
): string[] | null {
	const value = parseFrontMatterEntry(frontmatter, /^tags?$/i)
	if (value === null) return null
	const items = Array.isArray(value) ? value : `${value}`.split(/[,\s]+/)
	const tags = items
		.map((item) => `${item}`.trim())
		.filter(Boolean)
		.map((tag) => (tag.startsWith("#") ? tag : `#${tag}`))
	return tags.length > 0 ? tags : null
}

export function getAllTags(cache: CachedMetadata): string[] | null {
	const tags = [
		...(parseFrontMatterTags(cache.frontmatter) ?? []),
		...(cache.tags ?? []).map(({ tag }) => tag),
	]
	return tags
}

export function iterateRefs(refs: Reference[], callback: (ref: Reference) => unknown): boolean {
	return refs.some((ref) => callback(ref) === true)
}

export function iterateCacheRefs(
	cache: CachedMetadata,
	callback: (ref: Reference) => unknown,
): boolean {
	return iterateRefs([...(cache.links ?? []), ...(cache.embeds ?? [])], callback)
}

export function stripHeading(heading: string): string {
	return heading
		.replace(/[!"#$%&()*+,.:;<=>?@^`{|}~/[\]\\\r\n]/g, " ")
		.replace(/\s+/g, " ")
		.trim()
}

export function stripHeadingForLink(heading: string): string {
	return heading
		.replace(/([:#|^\\\r\n]|%%|\[\[|]])/g, " ")
		.replace(/\s+/g, " ")
		.trim()
}

export function resolveSubpath(cache: CachedMetadata, subpath: string): object | null {
	const parts = subpath.split("#").filter(Boolean)
	const last = parts[parts.length - 1]
	if (!last) return null
	if (last.startsWith("^")) {
		const id = last.slice(1).toLowerCase()
		const block = cache.blocks?.[id]
		if (!block) return null
		const list = cache.listItems?.find((item) => item.id === id)
		return { type: "block", block, list, start: block.position.start, end: block.position.end }
	}
	const headings = cache.headings ?? []
	let index = -1
	let level = 0
	for (const part of parts) {
		const wanted = stripHeading(part).toLowerCase()
		index = headings.findIndex(
			(heading, position) =>
				position > index &&
				heading.level > level &&
				stripHeading(heading.heading).toLowerCase() === wanted,
		)
		if (index === -1) return null
		level = headings[index]?.level ?? 0
	}
	const current = headings[index]
	if (!current) return null
	const next =
		headings.find((heading, position) => position > index && heading.level <= current.level) ?? null
	return {
		type: "heading",
		current,
		next,
		start: current.position.start,
		end: next?.position.start ?? null,
	}
}
