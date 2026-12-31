import type { HostClient } from "../client"
import type { HTMLElement } from "../dom/element"
import type { MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import type { LeafSide, MenuInfo, WorkspaceState } from "../host"
import { missingApi, reportMissing } from "../missing"
import type { App } from "./app"
import { type EventRef, Events } from "./component"
import { getLinkpath, normalizePath, parseLinktext } from "./paths"
import { type HoverPopover, Menu } from "./popups"
import type { EditorOffer, EditorSuggest } from "./suggest"
import { debounce } from "./timing"
import type { TFile } from "./vault"
import { EmptyView, FileView, MarkdownView, type View } from "./views"

type PaneType = "tab" | "split" | "window"
type SplitDirection = "vertical" | "horizontal"

interface OpenViewState {
	state?: Record<string, unknown>
	eState?: Record<string, unknown>
	active?: boolean
}

interface ViewState {
	type: string
	state?: Record<string, unknown>
	active?: boolean
	pinned?: boolean
}

export type ViewCreator = (leaf: WorkspaceLeaf) => View

function div(cls: string, parent: Node | null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

export abstract class WorkspaceItem extends Events {
	parent: WorkspaceParent | null = null
	containerEl: HTMLElement

	constructor(cls: string) {
		super()
		this.containerEl = div(cls, null)
	}

	getRoot(): WorkspaceItem {
		return this.parent?.getRoot() ?? this
	}

	getContainer(): WorkspaceItem {
		return this.getRoot()
	}
}

export abstract class WorkspaceParent extends WorkspaceItem {
	children: WorkspaceItem[] = []

	$add(item: WorkspaceItem): void {
		item.parent = this
		this.children.push(item)
		this.containerEl.appendChild(item.containerEl)
	}

	$remove(item: WorkspaceItem): void {
		const index = this.children.indexOf(item)
		if (index !== -1) this.children.splice(index, 1)
		item.parent = null
		item.containerEl.remove()
	}
}

export class WorkspaceSplit extends WorkspaceParent {}
export class WorkspaceTabs extends WorkspaceParent {}
export class WorkspaceFloating extends WorkspaceParent {}
export abstract class WorkspaceContainer extends WorkspaceSplit {}
export class WorkspaceWindow extends WorkspaceContainer {}

export class WorkspaceRoot extends WorkspaceContainer {
	win = globalThis.window
	doc = globalThis.document
}

declare global {
	var window: unknown
	var document: unknown
}

export class WorkspaceSidedock extends WorkspaceSplit {
	collapsed = false

	toggle(): void {
		if (this.collapsed) this.expand()
		else this.collapse()
	}

	collapse(): void {
		reportMissing("WorkspaceSidedock.collapse")
	}

	expand(): void {
		reportMissing("WorkspaceSidedock.expand")
	}
}

export class WorkspaceMobileDrawer extends WorkspaceSidedock {}

export type ObsidianProtocolHandler = (
	parameters: Record<string, string> & { action: string },
) => unknown

interface RibbonItem {
	id: string
	title: string
	icon: string
	hidden: boolean
	buttonEl: HTMLElement
	callback: (event: MouseEvent) => unknown
}

export class WorkspaceRibbon {
	readonly items: RibbonItem[] = []
	readonly containerEl = div("workspace-ribbon side-dock-ribbon", null)
	readonly ribbonItemsEl = div("side-dock-actions", this.containerEl)

	/** Undocumented. Plugins call it after they change `hidden`. */
	onChange(_save?: boolean): void {
		for (const { buttonEl, hidden } of this.items) buttonEl.style.display = hidden ? "none" : ""
	}
}

interface LayoutItem {
	id: string
	type: string
	state?: ViewState
	children?: LayoutItem[]
}

function leavesOf(item: LayoutItem): LayoutItem[] {
	return item.type === "leaf" ? [item] : (item.children ?? []).flatMap(leavesOf)
}

export class WorkspaceLeaf extends WorkspaceItem {
	static $nextId = 1

	readonly id = `leaf-${WorkspaceLeaf.$nextId++}`
	readonly app: App
	readonly $side: LeafSide
	view: View
	hoverPopover: HoverPopover | null = null
	pinned = false
	group: string | null = null
	/** Whether the host shows this leaf as a pane of its own. */
	$announced = false
	/** A new view gets its state before the host shows it, so that the host knows its file. */
	$settling = false

	constructor(app: App, side: LeafSide) {
		super("workspace-leaf")
		this.app = app
		this.$side = side
		this.view = new EmptyView(this)
		this.containerEl.appendChild(this.view.containerEl)
	}

	get isDeferred(): boolean {
		return false
	}

	async loadIfDeferred(): Promise<void> {}

	async openFile(file: TFile, openState: OpenViewState = {}): Promise<void> {
		const { workspace } = this.app
		const creator = workspace.$creatorForExtension(file.extension)
		if (creator) {
			const state = { ...openState.state, file: file.path }
			await this.setViewState({ type: creator, state, active: openState.active ?? true })
			return
		}
		await this.setViewState({
			type: "markdown",
			state: { ...openState.state, file: file.path },
			active: openState.active ?? true,
		})
		if (openState.eState) this.view.setEphemeralState(openState.eState)
	}

	async open(view: View): Promise<View> {
		const previous = this.view
		this.view = view
		this.containerEl.replaceChildren(view.containerEl)
		await previous.$close()
		await view.$open()
		this.app.workspace.$leafChanged(this)
		return view
	}

	getViewState(): ViewState {
		return { type: this.view.getViewType(), state: this.view.getState(), pinned: this.pinned }
	}

	async setViewState(viewState: ViewState, eState?: unknown): Promise<void> {
		const { workspace, vault } = this.app
		const { type, state = {} } = viewState
		if (type === this.view.getViewType() && type !== "markdown") {
			await this.view.setState(state, { history: false })
		} else if (type === "markdown") {
			const file = typeof state.file === "string" ? vault.getFileByPath(state.file) : null
			if (file) await workspace.$openHostFile(file, this)
		} else if (type === "empty") await this.open(new EmptyView(this))
		else {
			const creator = workspace.$creators.get(type)
			if (!creator) {
				reportMissing(`view type "${type}"`)
				return
			}
			this.$settling = true
			try {
				await this.open(creator(this))
				await this.view.setState(state, { history: false })
			} finally {
				this.$settling = false
			}
			workspace.$leafChanged(this)
		}
		if (eState !== undefined) this.view.setEphemeralState(eState)
		if (viewState.active) workspace.setActiveLeaf(this)
	}

	getEphemeralState(): unknown {
		return this.view.getEphemeralState()
	}

	setEphemeralState(state: unknown): void {
		this.view.setEphemeralState(state)
	}

	togglePinned(): void {
		this.setPinned(!this.pinned)
	}

	setPinned(pinned: boolean): void {
		this.pinned = pinned
		this.trigger("pinned-change", pinned)
	}

	setGroupMember(other: WorkspaceLeaf): void {
		other.group ??= other.id
		this.setGroup(other.group)
	}

	setGroup(group: string): void {
		this.group = group
		this.trigger("group-change", group)
	}

	detach(): void {
		this.app.workspace.$detach(this)
	}

	getIcon(): string {
		return this.view.getIcon()
	}

	getDisplayText(): string {
		return this.view.getDisplayText()
	}

	onResize(): void {
		this.view.onResize()
	}

	/** Undocumented. Plugins call it when a view has a new title or icon. */
	updateHeader(): void {
		if (this.$announced) this.app.workspace.$announce(this)
	}

	/** Undocumented. Makes the view again with the state that it has. */
	async rebuildView(): Promise<void> {
		const { view, app } = this
		if (view instanceof MarkdownView) throw missingApi("WorkspaceLeaf.rebuildView of a note")
		const creator = app.workspace.$creators.get(view.getViewType())
		if (!creator) return
		const state = view.getState()
		await this.open(creator(this))
		await this.view.setState(state, { history: false })
	}
}

/** Undocumented. It knows Markdown and the views of this plugin, because each has its own runtime. */
export class ViewRegistry {
	readonly #workspace: Workspace

	constructor(workspace: Workspace) {
		this.#workspace = workspace
	}

	get viewByType(): Record<string, ViewCreator> {
		return Object.fromEntries(this.#workspace.$creators)
	}

	get typeByExtension(): Record<string, string> {
		return { md: "markdown", ...Object.fromEntries(this.#workspace.$extensions) }
	}

	getTypeByExtension(extension: string): string | undefined {
		return this.typeByExtension[extension]
	}

	getViewCreatorByType(type: string): ViewCreator | undefined {
		return this.#workspace.$creators.get(type)
	}

	isExtensionRegistered(extension: string): boolean {
		return extension in this.typeByExtension
	}

	unregisterView(type: string): void {
		this.#workspace.$creators.delete(type)
	}

	unregisterExtensions(extensions: string[]): void {
		for (const extension of extensions) this.#workspace.$extensions.delete(extension)
	}
}

export class Workspace extends Events {
	readonly app: App
	readonly $client: HostClient
	readonly $creators = new Map<string, ViewCreator>()
	readonly $extensions = new Map<string, string>()
	readonly protocolHandlers = new Map<string, ObsidianProtocolHandler>()
	readonly $layoutCallbacks: (() => unknown)[] = []
	readonly containerEl: HTMLElement
	readonly leftRibbon = new WorkspaceRibbon()
	readonly rightRibbon = new WorkspaceRibbon()
	readonly leftSplit: WorkspaceSidedock
	readonly rightSplit: WorkspaceSidedock
	readonly rootSplit = new WorkspaceRoot("workspace-split mod-vertical mod-root")
	/** No pane opens in a window of its own, so it stays empty. */
	readonly floatingSplit = new WorkspaceFloating("workspace-split mod-floating")
	readonly requestSaveLayout = debounce(async () => {}, 2_000)
	readonly editorSuggest = { suggests: [] as EditorSuggest<unknown>[] }
	$offer: EditorOffer | null = null
	$ownEditor: MarkdownView | null = null
	layoutReady = false
	activeLeaf: WorkspaceLeaf | null = null
	/** Mirrors the host's tab of a file. A view of the plugin takes the place of that tab. */
	$hostLeaf: WorkspaceLeaf | null = null
	/** The view that the host says is active. */
	$focusedLeaf: WorkspaceLeaf | null = null
	$recentLeaf: WorkspaceLeaf | null = null
	$lastFiles: string[] = []
	$shownFile: TFile | null = null
	$following: Promise<void> = Promise.resolve()
	/** What the host already shows, so that showing it here does not ask the host again. */
	$followedPath: string | null = null

	constructor(app: App, client: HostClient, parent: HTMLElement) {
		super()
		this.app = app
		this.$client = client
		this.containerEl = div("workspace", parent)
		this.leftRibbon.containerEl.classList.add("mod-left")
		this.containerEl.append(this.leftRibbon.containerEl)
		const Side = app.$mobile ? WorkspaceMobileDrawer : WorkspaceSidedock
		this.leftSplit = new Side("workspace-split mod-horizontal mod-left-split")
		this.rightSplit = new Side("workspace-split mod-horizontal mod-right-split")
		this.containerEl.append(
			this.leftSplit.containerEl,
			this.rootSplit.containerEl,
			this.rightSplit.containerEl,
		)
	}

	/** A plugin puts the owner of an editor of its own here while a person writes in it. */
	get activeEditor(): MarkdownView | null {
		if (this.$ownEditor) return this.$ownEditor
		const view = this.$hostEditor
		return view?.editor.$isShown ? view : null
	}

	set activeEditor(editor: MarkdownView | null) {
		this.$ownEditor = editor === this.$hostEditor ? null : editor
	}

	get $hostEditor(): MarkdownView | null {
		const view = this.$hostLeaf?.view
		return view instanceof MarkdownView ? view : null
	}

	onLayoutReady(callback: () => unknown): void {
		if (this.layoutReady) this.app.$watch(callback())
		else this.$layoutCallbacks.push(callback)
	}

	/** Undocumented. It changes the panes that this plugin can see, and leaves the others open. */
	async changeLayout(layout: { main?: LayoutItem }): Promise<void> {
		reportMissing("Workspace.changeLayout (the panes of the application stay open)")
		const wanted = layout.main ? leavesOf(layout.main) : []
		const kept = new Set(wanted.map(({ id }) => id))
		for (const leaf of this.$leavesIn(this.rootSplit)) {
			if (leaf !== this.$hostLeaf && !kept.has(leaf.id)) leaf.detach()
		}
		for (const { id, state } of wanted) {
			if (!state || state.type === "empty" || this.getLeafById(id)) continue
			await this.$createLeaf("main").setViewState(state)
		}
	}

	/** Undocumented. Like the rest of the workspace, it holds the panes that this plugin can see. */
	getLayout(): Record<string, unknown> {
		const describe = (id: string, parent: WorkspaceParent) => ({
			id,
			type: "split",
			direction: "vertical",
			children: this.$leavesIn(parent).map((leaf) => ({
				id: leaf.id,
				type: "leaf",
				state: { ...leaf.getViewState(), icon: leaf.getIcon(), title: leaf.getDisplayText() },
			})),
		})
		return {
			main: describe("main", this.rootSplit),
			left: describe("left", this.leftSplit),
			right: describe("right", this.rightSplit),
			active: this.activeLeaf?.id ?? null,
			lastOpenFiles: this.getLastOpenFiles(),
		}
	}

	createLeafInParent(parent: WorkspaceParent, _index: number): WorkspaceLeaf {
		return this.$createLeaf(this.$sideOf(parent))
	}

	createLeafBySplit(leaf: WorkspaceLeaf, _direction?: SplitDirection): WorkspaceLeaf {
		return this.$createLeaf(leaf.$side)
	}

	splitActiveLeaf(_direction?: SplitDirection): WorkspaceLeaf {
		return this.$createLeaf("main")
	}

	async duplicateLeaf(leaf: WorkspaceLeaf): Promise<WorkspaceLeaf> {
		const copy = this.$createLeaf(leaf.$side)
		await copy.setViewState(leaf.getViewState())
		return copy
	}

	getUnpinnedLeaf(): WorkspaceLeaf {
		return this.getLeaf(false)
	}

	getLeaf(newLeaf?: PaneType | boolean, _direction?: SplitDirection): WorkspaceLeaf {
		if (newLeaf === "window") return this.openPopoutLeaf()
		if (newLeaf) return this.$createLeaf("main")
		const { activeLeaf } = this
		if (activeLeaf?.$side === "main" && !activeLeaf.pinned) return activeLeaf
		return this.$hostLeaf ?? this.$createLeaf("main")
	}

	moveLeafToPopout(): never {
		throw missingApi("Workspace.moveLeafToPopout")
	}

	openPopoutLeaf(): never {
		throw missingApi("Workspace.openPopoutLeaf")
	}

	async openLinkText(
		linktext: string,
		sourcePath: string,
		newLeaf?: PaneType | boolean,
		openViewState?: OpenViewState,
	): Promise<void> {
		const { subpath } = parseLinktext(linktext)
		const linkpath = getLinkpath(linktext)
		const { metadataCache, vault, fileManager } = this.app
		let file = metadataCache.getFirstLinkpathDest(linkpath, sourcePath)
		if (!file) {
			const path = normalizePath(/\.[^/.]+$/.test(linkpath) ? linkpath : `${linkpath}.md`)
			const parent = fileManager.getNewFileParent(sourcePath)
			file = await vault.create(
				path.includes("/") || parent.isRoot() ? path : `${parent.path}/${path}`,
				"",
			)
		}
		if (subpath) reportMissing("Workspace.openLinkText with a heading or block")
		await this.getLeaf(newLeaf).openFile(file, openViewState)
	}

	setActiveLeaf(leaf: WorkspaceLeaf): void {
		if (leaf === this.activeLeaf) return
		this.activeLeaf = leaf
		if (leaf.$side === "main") this.$recentLeaf = leaf
		if (leaf !== this.$hostLeaf && leaf !== this.$focusedLeaf) {
			this.$client.emit({ type: "leaf-revealed", id: leaf.id })
		}
		this.trigger("active-leaf-change", leaf)
	}

	getLeafById(id: string): WorkspaceLeaf | null {
		return this.$leaves().find((leaf) => leaf.id === id) ?? null
	}

	getGroupLeaves(group: string): WorkspaceLeaf[] {
		return this.$leaves().filter((leaf) => leaf.group === group)
	}

	getMostRecentLeaf(root: WorkspaceParent = this.rootSplit): WorkspaceLeaf | null {
		if (root !== this.rootSplit) return (root.children.at(-1) as WorkspaceLeaf | undefined) ?? null
		return this.$recentLeaf ?? this.$hostLeaf
	}

	getLeftLeaf(split: boolean): WorkspaceLeaf | null {
		return this.$sideLeaf("left", split)
	}

	getRightLeaf(split: boolean): WorkspaceLeaf | null {
		return this.$sideLeaf("right", split)
	}

	async ensureSideLeaf(
		type: string,
		side: string,
		options: { active?: boolean; split?: boolean; reveal?: boolean; state?: unknown } = {},
	): Promise<WorkspaceLeaf> {
		let leaf = this.getLeavesOfType(type)[0]
		if (!leaf) {
			leaf = this.$createLeaf(side === "left" || side === "primary" ? "left" : "right")
			await leaf.setViewState({
				type,
				state: options.state as Record<string, unknown>,
				active: options.active,
			})
		}
		if (options.reveal !== false) await this.revealLeaf(leaf)
		return leaf
	}

	getActiveViewOfType<Kind extends View>(
		type: abstract new (...args: never[]) => Kind,
	): Kind | null {
		const view = this.activeLeaf?.view
		if (view instanceof MarkdownView && !view.editor.$isShown) return null
		return view instanceof type ? view : null
	}

	/** Obsidian stopped using CodeMirror 5 editors, and there are none here either. */
	iterateCodeMirrors(_callback: (editor: unknown) => unknown): void {}

	/** Undocumented. Like `getActiveFile`, it is the last one used while a sidebar is active. */
	getActiveFileView(): FileView | null {
		const view = [this.activeLeaf, this.getMostRecentLeaf()]
			.map((leaf) => leaf?.view)
			.find((view) => view instanceof FileView)
		return view ?? null
	}

	registerHoverLinkSource(_id: string, _info: unknown): void {
		reportMissing("Plugin.registerHoverLinkSource (page previews do not reach plugins)")
	}

	unregisterHoverLinkSource(_id: string): void {}

	getActiveFile(): TFile | null {
		const { activeLeaf } = this
		const view = activeLeaf?.view
		if (view instanceof FileView && view.file) return view.file
		const { activeFile } = this.$state()
		return activeFile === null ? null : this.app.vault.getFileByPath(activeFile)
	}

	iterateRootLeaves(callback: (leaf: WorkspaceLeaf) => unknown): void {
		for (const leaf of this.$leavesIn(this.rootSplit)) callback(leaf)
	}

	iterateAllLeaves(callback: (leaf: WorkspaceLeaf) => unknown): void {
		for (const leaf of this.$leaves()) callback(leaf)
	}

	getLeavesOfType(viewType: string): WorkspaceLeaf[] {
		return this.$leaves().filter((leaf) => leaf.view.getViewType() === viewType)
	}

	detachLeavesOfType(viewType: string): void {
		for (const leaf of this.getLeavesOfType(viewType)) leaf.detach()
	}

	async revealLeaf(leaf: WorkspaceLeaf): Promise<void> {
		if (leaf !== this.$hostLeaf) this.$client.emit({ type: "leaf-revealed", id: leaf.id })
	}

	/** Undocumented. */
	get recentFileTracker(): { lastOpenFiles: string[] } {
		return { lastOpenFiles: this.$lastFiles }
	}

	getLastOpenFiles(): string[] {
		return [...this.$lastFiles]
	}

	updateOptions(): void {
		reportMissing("Workspace.updateOptions (editor extensions do not run)")
	}

	/** Undocumented. Adds what can be done with a link that a plugin draws. */
	handleLinkContextMenu(menu: Menu, link: string, sourcePath: string, leaf?: WorkspaceLeaf): true {
		const open = (title: string, icon: string, newLeaf: boolean) =>
			menu.addItem((item) =>
				item
					.setSection("open")
					.setTitle(title)
					.setIcon(icon)
					.onClick(() => this.openLinkText(link, sourcePath, newLeaf)),
			)
		open("Open Link", "file", false)
		open("Open in New Tab", "file-plus", true)
		const file = this.app.metadataCache.getFirstLinkpathDest(getLinkpath(link), sourcePath)
		if (file) this.trigger("file-menu", menu, file, "link-context-menu", leaf)
		return true
	}

	$state(): WorkspaceState {
		return this.$client.query({ type: "workspace.state" })
	}

	$leavesIn(parent: WorkspaceParent): WorkspaceLeaf[] {
		return parent.children as WorkspaceLeaf[]
	}

	$leaves(): WorkspaceLeaf[] {
		return [this.leftSplit, this.rootSplit, this.rightSplit].flatMap((parent) =>
			this.$leavesIn(parent),
		)
	}

	$sideOf(parent: WorkspaceParent): LeafSide {
		if (parent === this.leftSplit) return "left"
		return parent === this.rightSplit ? "right" : "main"
	}

	$parentFor(side: LeafSide): WorkspaceParent {
		if (side === "left") return this.leftSplit
		return side === "right" ? this.rightSplit : this.rootSplit
	}

	$createLeaf(side: LeafSide): WorkspaceLeaf {
		const leaf = new WorkspaceLeaf(this.app, side)
		this.$parentFor(side).$add(leaf)
		return leaf
	}

	$sideLeaf(side: "left" | "right", split: boolean): WorkspaceLeaf {
		const empty = this.$leavesIn(this.$parentFor(side)).find(
			(leaf) => leaf.view instanceof EmptyView,
		)
		return !split && empty ? empty : this.$createLeaf(side)
	}

	$detach(leaf: WorkspaceLeaf): void {
		if (!leaf.parent) return
		leaf.parent.$remove(leaf)
		if (this.activeLeaf === leaf) this.activeLeaf = this.$hostLeaf
		if (this.$recentLeaf === leaf) this.$recentLeaf = null
		if (this.$hostLeaf === leaf) this.$hostLeaf = null
		this.$retract(leaf)
		this.app.$watch(leaf.view.$close())
		this.trigger("layout-change")
	}

	$leafChanged(leaf: WorkspaceLeaf): void {
		if (leaf.$settling || !leaf.parent) return
		const { view } = leaf
		if (view instanceof MarkdownView || view instanceof EmptyView) this.$retract(leaf)
		else {
			const replacesFile = leaf === this.$hostLeaf
			if (replacesFile) this.$hostLeaf = null
			leaf.$announced = true
			this.$announce(leaf, replacesFile)
		}
		this.trigger("layout-change")
	}

	$announce(leaf: WorkspaceLeaf, replacesFile = false): void {
		const { view } = leaf
		this.$client.emit({
			type: "leaf-opened",
			leaf: {
				id: leaf.id,
				side: leaf.$side,
				viewType: view.getViewType(),
				title: view.getDisplayText(),
				icon: view.getIcon(),
				node: leaf.containerEl.$id,
				active: this.activeLeaf === leaf,
				file: view instanceof FileView ? (view.file?.path ?? null) : null,
				replacesFile,
			},
		})
	}

	$creatorForExtension(extension: string): string | undefined {
		return this.$extensions.get(extension)
	}

	$retract(leaf: WorkspaceLeaf): void {
		if (!leaf.$announced) return
		leaf.$announced = false
		this.$client.emit({ type: "leaf-closed", id: leaf.id })
	}

	/** Shows `file` in the host's editor, which `leaf` mirrors from then on. */
	async $openHostFile(file: TFile, leaf: WorkspaceLeaf): Promise<void> {
		const { path } = file
		const previous = this.$hostLeaf
		// The host can say that the file is active before it answers.
		this.$hostLeaf = leaf
		const isShown = !leaf.$announced && path === this.$state().activeFile
		if (path !== this.$followedPath && !isShown) {
			const newTab = leaf !== previous && previous !== null
			try {
				await this.$client.call({ type: "workspace.open-file", path, target: "active", newTab })
			} catch (error) {
				this.$hostLeaf = previous
				throw error
			}
		}
		if (previous && previous !== leaf) this.$detach(previous)
		this.app.$editor.$refresh()
		if (file.extension === "md") {
			if (!(leaf.view instanceof MarkdownView)) await leaf.open(new MarkdownView(leaf))
			await (leaf.view as MarkdownView).loadFile(file)
		} else await leaf.open(new EmptyView(leaf))
		this.$fileShown(file, leaf)
	}

	/**
	 * A plugin that has just loaded sees no file or view before its first frame ended, because UI
	 * frameworks subscribe to its state only then. In Obsidian the layout takes longer than that.
	 */
	$waitForFrame(): void {
		const frame = new Promise<void>((resolve) =>
			requestAnimationFrame(() => setTimeout(resolve, 0)),
		)
		this.$following = this.$following.then(() => frame)
	}

	/** The host's active tab changed. Changes are followed in order, one at a time. */
	$showHostFile(path: string | null): Promise<void> {
		const shown = this.$following.then(() => this.$follow(path))
		this.$following = shown.catch(() => {})
		return shown
	}

	/** The user went to a view of the plugin. */
	$focusLeaf(id: string): Promise<void> {
		const focused = this.$following.then(() => {
			const leaf = this.getLeafById(id)
			if (!leaf || leaf === this.activeLeaf) return
			this.$focusedLeaf = leaf
			try {
				this.setActiveLeaf(leaf)
			} finally {
				this.$focusedLeaf = null
			}
			const file = leaf.view instanceof FileView ? leaf.view.file : null
			if (file) this.$fileShown(file, leaf)
		})
		this.$following = focused.catch(() => {})
		return focused
	}

	/** The leaf goes through the methods that plugins can wrap. */
	async $follow(path: string | null): Promise<void> {
		const file = path === null ? null : this.app.vault.getFileByPath(path)
		const leaf = this.$hostLeaf ?? this.$createLeaf("main")
		this.$hostLeaf = leaf
		this.app.$editor.$refresh()
		const known = leaf.view instanceof FileView ? leaf.view.file : null
		this.$followedPath = path
		try {
			if (!file) await leaf.open(new EmptyView(leaf))
			else if (file !== known) await leaf.openFile(file, { active: false })
		} finally {
			this.$followedPath = null
		}
		this.$fileShown(file, leaf)
	}

	$fileShown(file: TFile | null, leaf: WorkspaceLeaf): void {
		if (file === this.$shownFile && leaf === this.activeLeaf) return
		if (file) {
			const others = this.$lastFiles.filter((path) => path !== file.path)
			this.$lastFiles = [file.path, ...others].slice(0, 10)
		}
		this.$shownFile = file
		this.$ownEditor = null
		this.activeLeaf = leaf
		this.$recentLeaf = leaf
		this.trigger("active-leaf-change", leaf)
		this.trigger("file-open", file)
	}

	$editorChanged(): void {
		const view = this.$hostEditor
		if (!view?.file) return
		this.trigger("editor-change", view.editor, view)
	}

	override on(name: string, callback: (...data: never[]) => unknown, context?: unknown): EventRef {
		if (!this.$refs.has(name)) {
			if (name === "file-menu") this.$client.emit({ type: "adds-to-menu", menu: "file" })
			if (name === "editor-menu") this.$client.emit({ type: "adds-to-menu", menu: "editor" })
		}
		return super.on(name, callback, context)
	}

	$fileMenu(path: string): MenuInfo | null {
		const file = this.app.vault.getAbstractFileByPath(path)
		if (!file) return null
		const menu = new Menu()
		this.trigger("file-menu", menu, file, "file-explorer-context-menu", null)
		return menu.$offer()
	}

	$editorMenu(path: string): MenuInfo | null {
		// The question can overtake the message that the selection changed.
		this.app.$editor.$refresh()
		const view = this.$hostEditor
		if (view?.file?.path !== path) return null
		const menu = new Menu()
		this.trigger("editor-menu", menu, view.editor, view)
		return menu.$offer()
	}

	/** Asks the plugin's suggesters one after the other while a person types in a note. */
	async $suggest(path: string): Promise<Omit<EditorOffer, "choose"> | null> {
		// The question can overtake the message that the text changed.
		this.app.$editor.$refresh()
		const view = this.$hostEditor
		this.$offer = null
		if (view?.file?.path !== path) return null
		for (const suggest of this.editorSuggest.suggests) {
			const offer = await suggest.$offer(view.editor, view.file)
			if (offer) {
				this.$offer = offer
				const { from, to, items } = offer
				return { from, to, items }
			}
		}
		return null
	}

	$layoutIsReady(): void {
		this.layoutReady = true
		for (const callback of this.$layoutCallbacks.splice(0)) {
			try {
				this.app.$watch(callback())
			} catch (error) {
				this.app.$report(error)
			}
		}
		this.trigger("layout-ready")
		this.trigger("layout-change")
	}
}
