import bash from "highlight.js/lib/languages/bash"
import c from "highlight.js/lib/languages/c"
import cpp from "highlight.js/lib/languages/cpp"
import csharp from "highlight.js/lib/languages/csharp"
import css from "highlight.js/lib/languages/css"
import diff from "highlight.js/lib/languages/diff"
import go from "highlight.js/lib/languages/go"
import java from "highlight.js/lib/languages/java"
import javascript from "highlight.js/lib/languages/javascript"
import json from "highlight.js/lib/languages/json"
import markdown from "highlight.js/lib/languages/markdown"
import python from "highlight.js/lib/languages/python"
import rust from "highlight.js/lib/languages/rust"
import sql from "highlight.js/lib/languages/sql"
import typescript from "highlight.js/lib/languages/typescript"
import xml from "highlight.js/lib/languages/xml"
import yaml from "highlight.js/lib/languages/yaml"
import rehypeHighlight from "rehype-highlight"
import rehypeSanitize, { defaultSchema } from "rehype-sanitize"
import rehypeStringify from "rehype-stringify"
import remarkFrontmatterSyntax from "remark-frontmatter"
import remarkGfm from "remark-gfm"
import remarkParse from "remark-parse"
import remarkRehype from "remark-rehype"
import type { Plugin } from "unified"
import { unified } from "unified"

import { rehypeCallouts } from "@/markdown/plugins/callouts"
import { rehypeCodeChrome } from "@/markdown/plugins/codeChrome"
import { remarkStripFrontmatter } from "@/markdown/plugins/frontmatter"
import { rehypeInlineMarks } from "@/markdown/plugins/inlineMarks"
import { remarkFastTables } from "@/markdown/plugins/tables"
import { rehypeTaskList } from "@/markdown/plugins/taskList"
import { rehypeMarkdownUrlPolicy } from "@/markdown/plugins/urlPolicy"
import { rehypeWikiLinks } from "@/markdown/plugins/wikiLinks"

import {
	createRendererFeatureData,
	detectRendererFeatureFlags,
	getRendererFeatureFlags,
	type RendererFeatureFlags,
} from "./features"
import { normalizeMathDelimiters } from "./mathSyntax"

interface MathPipelinePlugins {
	remarkMath: (options?: { singleDollarTextMath?: boolean } | null) => undefined
	remarkPitayaInlineMath: Plugin
	rehypePitayaMath: Plugin
}

const markdownSanitizeSchema = {
	...defaultSchema,
	tagNames: [
		...(defaultSchema.tagNames ?? []),
		"annotation",
		"aside",
		"button",
		"mark",
		"math",
		"menclose",
		"mfrac",
		"mglyph",
		"mi",
		"mn",
		"mo",
		"mover",
		"mpadded",
		"mphantom",
		"mroot",
		"mrow",
		"ms",
		"mspace",
		"msqrt",
		"mstyle",
		"msub",
		"msubsup",
		"msup",
		"mtable",
		"mtd",
		"mtext",
		"mtr",
		"munder",
		"munderover",
		"path",
		"semantics",
		"svg",
	],
	attributes: {
		...defaultSchema.attributes,
		"*": [...(defaultSchema.attributes?.["*"] ?? []), "className"],
		a: [...(defaultSchema.attributes?.a ?? []), "data-wiki-link"],
		aside: ["className", "data-callout", "data-callout-fold", "style"],
		button: ["className", "type", "data-code-copy", "ariaLabel", "title"],
		mark: ["className"],
		details: [
			...(defaultSchema.attributes?.details ?? []),
			"className",
			"data-callout",
			"data-callout-fold",
			"style",
		],
		div: [...(defaultSchema.attributes?.div ?? []), "className", "title"],
		li: [...(defaultSchema.attributes?.li ?? []), "className", "data-offset", "data-task-item"],
		math: ["className", "display", "xmlns"],
		annotation: ["encoding"],
		menclose: ["notation"],
		mfrac: ["linethickness"],
		mo: [
			"accent",
			"fence",
			"largeop",
			"lspace",
			"movablelimits",
			"rspace",
			"separator",
			"stretchy",
		],
		mover: ["accent"],
		mpadded: ["depth", "height", "lspace", "voffset", "width"],
		mspace: ["depth", "height", "width"],
		mstyle: ["displaystyle", "scriptlevel"],
		mtable: ["columnalign", "columnlines", "columnspacing", "frame", "rowlines", "rowspacing"],
		mtd: ["columnalign", "rowalign"],
		mtr: ["columnalign", "rowalign"],
		munder: ["accentunder"],
		munderover: ["accent", "accentunder"],
		path: ["className", "d", "pathLength"],
		span: [
			...(defaultSchema.attributes?.span ?? []),
			"aria-checked",
			"className",
			"data-state",
			"data-tag",
			"data-task-checkbox",
			"role",
			"style",
			"title",
		],
		summary: [...(defaultSchema.attributes?.summary ?? []), "className", "data-callout-toggle"],
		svg: ["aria-hidden", "ariaHidden", "className", "focusable", "viewBox"],
	},
	protocols: {
		...defaultSchema.protocols,
		href: ["http", "https", "mailto"],
		src: ["http", "https", "asset", "pitaya", "data", "blob"],
	},
}

type RehypeHighlightTransformer = (tree: unknown, file: unknown) => unknown
type RehypeHighlightPlugin = (
	this: unknown,
	options: { detect: boolean; languages: Record<string, unknown> },
) => RehypeHighlightTransformer | undefined

interface RehypeElementNode {
	type: string
	tagName?: string
	properties?: Record<string, unknown>
	children?: RehypeElementNode[]
}

function hasClassName(node: RehypeElementNode, className: string): boolean {
	const classNames = node.properties?.className
	if (Array.isArray(classNames)) return classNames.includes(className)
	if (typeof classNames === "string") return classNames.split(/\s+/).includes(className)
	return false
}

function removeNonKatexSpanStyles(node: RehypeElementNode, insideKatex = false): void {
	const nextInsideKatex = insideKatex || hasClassName(node, "katex")
	if (
		node.type === "element" &&
		node.tagName === "span" &&
		!nextInsideKatex &&
		node.properties?.style
	) {
		delete node.properties.style
	}
	for (const child of node.children ?? []) removeNonKatexSpanStyles(child, nextInsideKatex)
}

const HIGHLIGHT_LANGUAGES = {
	bash,
	c,
	cpp,
	csharp,
	css,
	diff,
	go,
	java,
	javascript,
	json,
	markdown,
	python,
	rust,
	sql,
	typescript,
	xml,
	yaml,
	html: xml,
	js: javascript,
	ts: typescript,
	sh: bash,
	shell: bash,
	zsh: bash,
	yml: yaml,
	py: python,
	rs: rust,
	md: markdown,
	"c++": cpp,
	cs: csharp,
	jsx: javascript,
	tsx: typescript,
}

function createConditionalHighlight(): Plugin {
	const plugin = function conditionalHighlight(this: unknown) {
		const transformer = (rehypeHighlight as unknown as RehypeHighlightPlugin).call(this, {
			detect: false,
			languages: HIGHLIGHT_LANGUAGES,
		})
		if (typeof transformer !== "function") return
		return function transformHighlightedCode(this: unknown, tree: unknown, file: unknown) {
			if (!getRendererFeatureFlags(file).hasCodeBlocks) return tree
			return transformer.call(this, tree, file)
		}
	}
	return plugin as Plugin
}

function rehypeLimitMathStyles(): Plugin {
	const plugin: Plugin = function limitMathStyles() {
		return function transformMathStyles(tree) {
			removeNonKatexSpanStyles(tree as RehypeElementNode)
			return tree
		}
	}
	return plugin
}

function createRenderPipeline(useGfm: boolean, mathPlugins?: MathPipelinePlugins) {
	const pipeline = unified().use(remarkParse).use(remarkFrontmatterSyntax)
	if (mathPlugins) {
		pipeline.use(mathPlugins.remarkMath, { singleDollarTextMath: false })
	}
	if (useGfm) pipeline.use(remarkGfm)
	else pipeline.use(remarkFastTables)

	if (mathPlugins) pipeline.use(mathPlugins.remarkPitayaInlineMath)

	pipeline.use(remarkStripFrontmatter).use(remarkRehype, { allowDangerousHtml: false })

	if (mathPlugins) pipeline.use(mathPlugins.rehypePitayaMath)

	pipeline
		.use(rehypeCallouts)
		.use(rehypeWikiLinks)
		.use(rehypeInlineMarks)
		.use(rehypeTaskList)
		.use(createConditionalHighlight())
		.use(rehypeCodeChrome)
		.use(rehypeMarkdownUrlPolicy)
		.use(rehypeLimitMathStyles())
		.use(rehypeSanitize, markdownSanitizeSchema)
		.use(rehypeStringify)
	return pipeline
}

async function loadMathPipelinePlugins(): Promise<MathPipelinePlugins> {
	const [remarkMathModule, mathModule] = await Promise.all([
		import("remark-math"),
		import("@/markdown/plugins/math"),
	])
	return {
		remarkMath: remarkMathModule.default as MathPipelinePlugins["remarkMath"],
		remarkPitayaInlineMath: mathModule.remarkPitayaInlineMath as Plugin,
		rehypePitayaMath: mathModule.rehypePitayaMath as Plugin,
	}
}

type RenderPipeline = ReturnType<typeof createRenderPipeline>

const pipelines = new Map<string, Promise<RenderPipeline>>()

function getPipeline({ hasGfmSyntax, hasMath }: RendererFeatureFlags): Promise<RenderPipeline> {
	const key = `${hasGfmSyntax}:${hasMath}`
	const existing = pipelines.get(key)
	if (existing) return existing
	const mathPlugins = hasMath ? loadMathPipelinePlugins() : Promise.resolve(undefined)
	const created = mathPlugins.then((plugins) => createRenderPipeline(hasGfmSyntax, plugins))
	pipelines.set(key, created)
	created.catch(() => pipelines.delete(key))
	return created
}

/** The HTML that comes back is already sanitized. */
export async function renderMarkdown(markdown: string): Promise<string> {
	const features = detectRendererFeatureFlags(markdown)
	const pipeline = await getPipeline(features)
	return String(
		await pipeline.process({
			value: features.hasMath ? normalizeMathDelimiters(markdown) : markdown,
			data: createRendererFeatureData(features),
		}),
	)
}
