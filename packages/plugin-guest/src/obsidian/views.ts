import type { HTMLElement } from "../dom/element"
import type { MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import { missingApi, partialRecord, reportMissing } from "../missing"
import type { App } from "./app"
import { Component } from "./component"
import type { Editor } from "./editor"
import { setIcon, setTooltip } from "./icons"
import type { Scope } from "./keymap"
import { MarkdownPreviewView } from "./markdown"
import { createMetadataEditor } from "./metadata-editor"
import type { HoverPopover, Menu } from "./popups"
import { debounce } from "./timing"
import type { TFile } from "./vault"
import type { WorkspaceLeaf } from "./workspace"

const SAVE_DELAY = 2_000

export interface ViewStateResult {
	history: boolean
}

function div(cls: string, parent: Node | null = null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

export abstract class View extends Component {
	app: App
	icon = "file"
	navigation = false
	leaf: WorkspaceLeaf
	containerEl = div("workspace-leaf-content")
	scope: Scope | null = null

	constructor(leaf: WorkspaceLeaf) {
		super()
		this.leaf = leaf
		this.app = leaf.app
	}

	abstract getViewType(): string
	abstract getDisplayText(): string

	async onOpen(): Promise<void> {}

	async onClose(): Promise<void> {}

	getState(): Record<string, unknown> {
		return {}
	}

	async setState(_state: unknown, _result: ViewStateResult): Promise<void> {}

	getEphemeralState(): Record<string, unknown> {
		return {}
	}

	setEphemeralState(_state: unknown): void {}

	getIcon(): string {
		return this.icon
	}

	onResize(): void {}

	onPaneMenu(_menu: Menu, _source: string): void {}

	async $open(): Promise<void> {
		this.containerEl.setAttribute("data-type", this.getViewType())
		await this.load()
		await this.onOpen()
	}

	async $close(): Promise<void> {
		try {
			await this.onClose()
		} finally {
			this.unload()
			this.containerEl.remove()
		}
	}
}

export abstract class ItemView extends View {
	headerEl = div("view-header", this.containerEl)
	titleEl = div("view-header-title", this.headerEl)
	actionsEl = div("view-actions", this.headerEl)
	contentEl = div("view-content", this.containerEl)

	addAction(icon: string, title: string, callback: (event: MouseEvent) => unknown): HTMLElement {
		const action = div("clickable-icon view-action")
		setIcon(action, icon)
		setTooltip(action, title)
		action.addEventListener("click", callback as never)
		this.actionsEl.insertBefore(action, this.actionsEl.firstChild)
		return action
	}

	override async $open(): Promise<void> {
		this.titleEl.textContent = this.getDisplayText()
		await super.$open()
	}
}

export class EmptyView extends ItemView {
	getViewType(): string {
		return "empty"
	}

	getDisplayText(): string {
		return "New tab"
	}
}

export abstract class FileView extends ItemView {
	allowNoFile = false
	file: TFile | null = null
	override navigation = true

	getDisplayText(): string {
		return this.file?.basename ?? "No file"
	}

	override onload(): void {
		this.registerEvent(
			this.app.vault.on("rename", (file: TFile) => {
				if (file === this.file) this.app.$watch(this.onRename(file))
			}),
		)
		this.registerEvent(
			this.app.vault.on("delete", (file: TFile) => {
				if (file === this.file && !this.allowNoFile) this.leaf.detach()
			}),
		)
	}

	override getState(): Record<string, unknown> {
		return { ...super.getState(), file: this.file?.path ?? null }
	}

	override async setState(state: unknown, result: ViewStateResult): Promise<void> {
		const { file: path } = (state ?? {}) as { file?: string | null }
		if (path !== undefined) {
			await this.loadFile(path === null ? null : this.app.vault.getFileByPath(path))
		}
		await super.setState(state, result)
	}

	async loadFile(file: TFile | null): Promise<void> {
		if (file === this.file) return
		if (this.file) await this.onUnloadFile(this.file)
		this.file = file
		if (file) await this.onLoadFile(file)
		this.titleEl.textContent = this.getDisplayText()
	}

	async onLoadFile(_file: TFile): Promise<void> {}

	async onUnloadFile(_file: TFile): Promise<void> {}

	async onRename(_file: TFile): Promise<void> {
		this.titleEl.textContent = this.getDisplayText()
	}

	canAcceptExtension(_extension: string): boolean {
		return false
	}

	override async $close(): Promise<void> {
		await this.loadFile(null)
		await super.$close()
	}
}

export abstract class EditableFileView extends FileView {}

export abstract class TextFileView extends EditableFileView {
	data = ""
	/** What the file has. A plugin may write its changes to `data` before it asks for a save. */
	$saved = ""
	requestSave = debounce(() => this.app.$watch(this.save()), SAVE_DELAY)

	abstract getViewData(): string
	abstract setViewData(data: string, clear: boolean): void
	abstract clear(): void

	override onload(): void {
		super.onload()
		this.registerEvent(
			this.app.vault.on("modify", (file: TFile) => {
				if (file === this.file) this.app.$watch(this.$reload(file))
			}),
		)
	}

	override async onLoadFile(file: TFile): Promise<void> {
		this.data = await this.app.vault.read(file)
		this.$saved = this.data
		this.setViewData(this.data, true)
	}

	override async onUnloadFile(_file: TFile): Promise<void> {
		this.requestSave.cancel()
		await this.save(true)
	}

	async save(clear = false): Promise<void> {
		const data = this.getViewData()
		const { file } = this
		if (file && !file.deleted && data !== this.$saved) {
			const before = this.$saved
			this.data = data
			this.$saved = data
			try {
				await this.app.vault.modify(file, data)
			} catch (error) {
				this.$saved = before
				throw error
			}
		}
		if (clear) {
			this.data = ""
			this.$saved = ""
			this.clear()
		}
	}

	async $reload(file: TFile): Promise<void> {
		const data = await this.app.vault.read(file)
		if (data === this.$saved || file !== this.file) return
		this.data = data
		this.$saved = data
		this.setViewData(data, false)
	}
}

/** Stands for the host's editor on the active file. The host owns the text and draws it. */
export class MarkdownView extends TextFileView {
	editor: Editor = this.app.$editor
	previewMode = new MarkdownPreviewView(this)
	/** Undocumented. Older plugins find the editor there. */
	sourceMode = partialRecord("MarkdownView.sourceMode", { cmEditor: this.editor })
	metadataEditor = createMetadataEditor(this.editor)
	hoverPopover: HoverPopover | null = null
	currentMode = {
		type: "source",
		get: () => this.getViewData(),
		set: (data: string, clear: boolean) => this.setViewData(data, clear),
		getScroll: (): number => {
			throw missingApi("MarkdownSubView.getScroll")
		},
		applyScroll: (_scroll: number): void => {
			throw missingApi("MarkdownSubView.applyScroll")
		},
		/** Undocumented, with the next one. The host keeps the folds of its editor to itself. */
		getFoldInfo: (): null => {
			reportMissing("MarkdownSubView.getFoldInfo")
			return null
		},
		applyFoldInfo: (_folds: unknown): void => reportMissing("MarkdownSubView.applyFoldInfo"),
	}

	getViewType(): string {
		return "markdown"
	}

	getMode(): "source" | "preview" {
		return "source"
	}

	getViewData(): string {
		return this.editor.getValue()
	}

	setViewData(data: string, _clear: boolean): void {
		this.editor.setValue(data)
	}

	clear(): void {}

	showSearch(_replace = false): void {
		throw missingApi("MarkdownView.showSearch")
	}

	override canAcceptExtension(extension: string): boolean {
		return extension === "md"
	}

	override getState(): Record<string, unknown> {
		return { ...super.getState(), mode: "source", source: false }
	}

	override setEphemeralState(state: unknown): void {
		const { line } = (state ?? {}) as { line?: number }
		if (typeof line === "number") this.editor.setCursor({ line, ch: 0 })
		else if (state && Object.keys(state).length > 0) {
			reportMissing(`MarkdownView.setEphemeralState (${Object.keys(state).join(", ")})`)
		}
	}

	override async onLoadFile(_file: TFile): Promise<void> {}

	override async onUnloadFile(_file: TFile): Promise<void> {}

	override async $reload(_file: TFile): Promise<void> {}

	override async save(): Promise<void> {}
}
