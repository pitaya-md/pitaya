import type { HTMLElement } from "../dom/element"
import { missingApi, partialRecord, reportMissing } from "../missing"
import type { App } from "./app"
import { Component } from "./component"
import { EmbeddedMarkdownEditor, type MarkdownEditor } from "./embedded-editor"
import type { TFile } from "./vault"

interface EmbedContext {
	app: App
	containerEl: HTMLElement
}

type EmbedCreator = (context: EmbedContext, file: TFile | null, subpath: string) => Component

/** Plugins make one to find the class of its editor, and extend that. */
class MarkdownEmbed extends Component {
	readonly app: App
	readonly containerEl: HTMLElement
	readonly file: TFile | null
	readonly subpath: string
	editable = false
	editMode: MarkdownEditor | null = null

	constructor({ app, containerEl }: EmbedContext, file: TFile | null, subpath: string) {
		super()
		this.app = app
		this.containerEl = containerEl
		this.file = file
		this.subpath = subpath
	}

	set(_text: string): void {
		reportMissing("app.embedRegistry (the text of an embed)")
	}

	loadFile(): void {
		throw missingApi("app.embedRegistry (the text of an embed)")
	}

	showEditor(): void {
		this.editMode ??= this.addChild(new EmbeddedMarkdownEditor(this.app, this.containerEl, this))
	}
}

/** Undocumented. The host draws embeds, so a creator that a plugin registers is not asked yet. */
export class EmbedRegistry {
	readonly embedByExtension = partialRecord("app.embedRegistry.embedByExtension", {
		md(context: EmbedContext, file: TFile | null, subpath: string) {
			return new MarkdownEmbed(context, file, subpath)
		},
	}) as Record<string, EmbedCreator>

	getEmbedCreator(file: TFile): EmbedCreator | null {
		return this.embedByExtension[file.extension] ?? null
	}

	isExtensionRegistered(extension: string): boolean {
		return extension in this.embedByExtension
	}

	registerExtension(extension: string, creator: EmbedCreator): void {
		reportMissing("app.embedRegistry.registerExtension (embeds are not drawn by plugins)")
		this.embedByExtension[extension] = creator
	}

	registerExtensions(extensions: string[], creator: EmbedCreator): void {
		for (const extension of extensions) this.registerExtension(extension, creator)
	}

	unregisterExtension(extension: string): void {
		delete this.embedByExtension[extension]
	}

	unregisterExtensions(extensions: string[]): void {
		for (const extension of extensions) this.unregisterExtension(extension)
	}
}
