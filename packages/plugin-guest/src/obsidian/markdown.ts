import type { HTMLElement } from "../dom/element"
import { createHtml } from "../dom/extensions"
import { parseMarkup } from "../dom/markup"
import type { Node } from "../dom/node"
import type { DocumentFragment } from "../dom/parent"
import type { SectionInfo } from "../host"
import { missingApi, reportMissing } from "../missing"
import type { App } from "./app"
import { Component } from "./component"
import { showNoteEmbeds } from "./note-pictures"
import type { HoverPopover } from "./popups"
import type { TFile } from "./vault"
import type { MarkdownView } from "./views"

export interface MarkdownPostProcessorContext {
	docId: string
	sourcePath: string
	frontmatter: unknown
	addChild(child: MarkdownRenderChild): void
	getSectionInfo(element: HTMLElement): SectionInfo | null
}

export interface MarkdownPostProcessor {
	(element: HTMLElement, context: MarkdownPostProcessorContext): unknown
	sortOrder?: number
	/** The language of a code block processor. */
	$language?: string
	$handler?: CodeBlockHandler
}

type CodeBlockHandler = (
	source: string,
	element: HTMLElement,
	context: MarkdownPostProcessorContext,
) => unknown

const forbiddenElements =
	"script, iframe, object, embed, base, meta, link, form[action], style, frame, frameset"
const urlAttributes = new Set(["href", "src", "xlink:href", "action", "formaction", "srcset"])
const safeUrl = /^(?:https?:|mailto:|obsidian:|app:|tel:|data:image\/|[^:]*$|[./#?])/i

export function sanitizeHTMLToDom(html: string): DocumentFragment {
	const fragment = parseMarkup(html, null)
	for (const element of [...fragment.querySelectorAll(forbiddenElements)]) element.remove()
	for (const element of fragment.querySelectorAll("*")) {
		for (const { name, value } of [...element.attributes]) {
			const lower = name.toLowerCase()
			const unsafe = urlAttributes.has(lower) && !safeUrl.test(value.replace(/\s/g, ""))
			if (lower.startsWith("on") || lower === "srcdoc" || unsafe) element.removeAttribute(name)
		}
	}
	return fragment
}

export class MarkdownRenderChild extends Component {
	containerEl: HTMLElement

	constructor(containerEl: HTMLElement) {
		super()
		this.containerEl = containerEl
	}
}

// biome-ignore lint/complexity/noStaticOnlyClass: Obsidian exports a class with static methods
export class MarkdownPreviewRenderer {
	/** Undocumented. By language. Those of other plugins are not here. */
	static readonly codeBlockPostProcessors: Record<string, CodeBlockHandler> = {}
	static $processors: { id: number; processor: MarkdownPostProcessor }[] = []
	static $nextId = 1

	/** The host learns of each processor, so that it only sends the sections that need one. */
	static registerPostProcessor(processor: MarkdownPostProcessor, sortOrder?: number): void {
		if (sortOrder !== undefined) processor.sortOrder = sortOrder
		const id = MarkdownPreviewRenderer.$nextId++
		currentApp().$client.query({
			type: "processor.add",
			id,
			language: processor.$language ?? null,
			sortOrder: processor.sortOrder ?? 0,
		})
		MarkdownPreviewRenderer.$processors.push({ id, processor })
		if (processor.$language !== undefined && processor.$handler) {
			MarkdownPreviewRenderer.codeBlockPostProcessors[processor.$language] = processor.$handler
		}
		MarkdownPreviewRenderer.$processors.sort(
			(left, right) => (left.processor.sortOrder ?? 0) - (right.processor.sortOrder ?? 0),
		)
	}

	static unregisterPostProcessor(processor: MarkdownPostProcessor): void {
		const known = MarkdownPreviewRenderer.$processors.find((it) => it.processor === processor)
		if (!known) return
		MarkdownPreviewRenderer.$processors = MarkdownPreviewRenderer.$processors.filter(
			(it) => it !== known,
		)
		if (processor.$language !== undefined) {
			delete MarkdownPreviewRenderer.codeBlockPostProcessors[processor.$language]
		}
		currentApp().$client.emit({ type: "processor-removed", id: known.id })
	}

	/** Undocumented, and the same as the plugin's own method for it. */
	static registerCodeBlockPostProcessor(language: string, handler: CodeBlockHandler): void {
		MarkdownPreviewRenderer.registerPostProcessor(
			MarkdownPreviewRenderer.createCodeBlockPostProcessor(language, handler),
		)
	}

	static unregisterCodeBlockPostProcessor(language: string): void {
		const known = MarkdownPreviewRenderer.$processors.find(
			({ processor }) => processor.$language === language,
		)
		if (known) MarkdownPreviewRenderer.unregisterPostProcessor(known.processor)
	}

	static createCodeBlockPostProcessor(
		language: string,
		handler: CodeBlockHandler,
	): MarkdownPostProcessor {
		const processor: MarkdownPostProcessor = async (element, context) => {
			for (const code of element.querySelectorAll(`pre > code.language-${CSS.escape(language)}`)) {
				const block = createHtml("div", `block-language-${language}`) as HTMLElement
				code.parentElement?.replaceWith(block)
				await handler((code.textContent ?? "").replace(/\n$/, ""), block, context)
			}
		}
		processor.$language = language
		processor.$handler = handler
		return processor
	}
}

declare const CSS: { escape(text: string): string }

let nextDocument = 1

/** One processor's failure does not keep the others from the section. */
export async function runPostProcessors(
	app: App,
	element: HTMLElement,
	context: MarkdownPostProcessorContext,
): Promise<void> {
	for (const { processor } of MarkdownPreviewRenderer.$processors) {
		try {
			await processor(element, context)
		} catch (error) {
			app.$report(error)
		}
	}
}

async function renderInto(
	app: App,
	markdown: string,
	element: HTMLElement,
	sourcePath: string,
	component: Component,
): Promise<void> {
	const html = await app.$client.call<string>({ type: "markdown.render", markdown, sourcePath })
	const content = createHtml("div") as HTMLElement
	content.appendChild(sanitizeHTMLToDom(html))
	showNoteEmbeds(app, content, sourcePath)
	const file = app.vault.getFileByPath(sourcePath)
	const context: MarkdownPostProcessorContext = {
		docId: `rendered-${nextDocument++}`,
		sourcePath,
		frontmatter: file && app.metadataCache.getFileCache(file)?.frontmatter,
		addChild: (child) => {
			component.addChild(child)
		},
		getSectionInfo: () => null,
	}
	await runPostProcessors(app, content, context)
	element.append(...(content.$children() as Node[]))
}

export abstract class MarkdownRenderer extends MarkdownRenderChild {
	hoverPopover: HoverPopover | null = null

	static renderMarkdown(
		markdown: string,
		element: HTMLElement,
		sourcePath: string,
		component: Component,
	): Promise<void> {
		return renderInto(currentApp(), markdown, element, sourcePath, component)
	}

	static render(
		app: App,
		markdown: string,
		element: HTMLElement,
		sourcePath: string,
		component: Component,
	): Promise<void> {
		return renderInto(app, markdown, element, sourcePath, component)
	}
}

let activeApp: App | null = null

export function setCurrentApp(app: App): void {
	activeApp = app
}

export function currentApp(): App {
	if (!activeApp) throw new Error("The app is not ready")
	return activeApp
}

/** The host draws reading view itself, so this only offers the text. */
export class MarkdownPreviewView extends MarkdownRenderer {
	readonly $view: MarkdownView

	constructor(view: MarkdownView) {
		super(createHtml("div", "markdown-reading-view") as HTMLElement)
		this.$view = view
	}

	get app(): App {
		return this.$view.app
	}

	get file(): TFile | null {
		return this.$view.file
	}

	get(): string {
		return this.$view.getViewData()
	}

	set(data: string, clear: boolean): void {
		this.$view.setViewData(data, clear)
	}

	clear(): void {}

	rerender(_full = false): void {
		reportMissing("MarkdownPreviewView.rerender")
	}

	getScroll(): number {
		throw missingApi("MarkdownPreviewView.getScroll")
	}

	applyScroll(_scroll: number): void {
		throw missingApi("MarkdownPreviewView.applyScroll")
	}
}
