import type { ModalOpenOptions, PluginViewState, ViewDescriptor } from "@pitaya.md/api"
import type { HostClient } from "../client"
import type { Element, HTMLElement } from "../dom/element"
import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import type { HostMessage, LeafSide, OpenTarget } from "../host"
import { setTooltip } from "../obsidian/icons"
import { sanitizeHTMLToDom } from "../obsidian/markdown"
import {
	ShownView,
	type ViewContribution,
	type ViewFrame,
	type ViewHost,
	viewsOf,
} from "./shown-view"
import type { Views } from "./surface"
import { patch } from "./view-elements"
import { type Dispatch, toElements } from "./view-nodes"

const sides: Record<string, LeafSide> = {
	tab: "main",
	"sidebar-left": "left",
	"sidebar-right": "right",
}

function div(cls: string, parent: Node | null = null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

/** Draws what a view returns below `content`. */
class DocumentFrame implements ViewFrame {
	readonly #client: HostClient
	readonly #content: HTMLElement
	readonly #report: (error: unknown) => void
	readonly #dispatch: Dispatch

	constructor(
		client: HostClient,
		content: HTMLElement,
		report: (error: unknown) => void,
		dispatch: Dispatch,
	) {
		this.#client = client
		this.#content = content
		this.#report = report
		this.#dispatch = dispatch
		content.classList.add("view-root")
	}

	showLoading(): void {
		this.show({ type: "text", tone: "muted", value: "Loading…" })
	}

	show(descriptor: ViewDescriptor): void {
		const elements = toElements(descriptor, this.#dispatch)
		patch(this.#content, elements, (markdown, into) => this.#renderMarkdown(markdown, into))
	}

	showFailure(message: string): void {
		this.show({ type: "alert", tone: "danger", title: "This view crashed", message })
	}

	#renderMarkdown(markdown: string, into: Element): void {
		into.setAttribute("data-source", markdown)
		this.#client
			.call<string>({ type: "markdown.render", markdown, sourcePath: "" })
			.then((html) => {
				if (into.getAttribute("data-source") === markdown) {
					into.replaceChildren(sanitizeHTMLToDom(html))
				}
			})
			.catch(this.#report)
	}
}

interface Leaf {
	id: string
	view: ViewContribution
	element: HTMLElement
	shown: ShownView
}

/** The views of a plugin in tabs, sidebars and dialogs. */
export class DocumentViews implements Views {
	readonly #client: HostClient
	readonly #body: HTMLElement
	readonly #host: ViewHost
	readonly #container: HTMLElement
	readonly #leaves = new Map<string, Leaf>()
	readonly #modals = new Map<string, HTMLElement>()
	#nextId = 1

	constructor(client: HostClient, body: HTMLElement, host: ViewHost) {
		this.#client = client
		this.#body = body
		this.#host = host
		this.#container = div("app-container", body)
	}

	get #views(): readonly ViewContribution[] {
		return viewsOf(this.#host.definition)
	}

	/** Tells the host about the views. No code of the plugin runs before one is on the screen. */
	add(): void {
		for (const view of this.#views) {
			if (view.location === "tab") this.#client.emit({ type: "view-added", viewType: view.id })
			else if (view.location !== "modal") this.#openLeaf(view)
		}
	}

	/** Shows a view, and returns the id of its pane or dialog. */
	open(id: string, target?: OpenTarget): string {
		const view = this.#views.find((view) => view.id === id)
		if (!view) throw new Error(`The plugin has no view "${id}"`)
		if (view.location === "modal") return this.openModal(id) ?? ""
		const known = [...this.#leaves.values()].find((leaf) => leaf.view === view)
		if (!known && view.location === "tab") return this.#openLeaf(view, target)
		const leaf = known?.id ?? this.#openLeaf(view)
		this.#client.emit({ type: "leaf-revealed", id: leaf })
		return leaf
	}

	openModal(id: string, options: ModalOpenOptions = {}): string | null {
		const view = this.#views.find((view) => view.id === id && view.location === "modal")
		if (!view) return null
		const instance = `${this.#host.definition.manifest.id}:modal-${this.#nextId++}`
		const container = div("modal-container mod-dim")
		const close = () => this.closeModal(instance)
		div("modal-bg", container).addEventListener("click", close)
		const modal = div("modal", container)
		const button = div("modal-close-button clickable-icon", modal)
		setTooltip(button, "Close")
		button.addEventListener("click", close)
		div("modal-title", modal).textContent = options.title ?? view.label
		const shown = this.#show(view, div("modal-content", modal), options.initialState)
		this.#modals.set(instance, container)
		this.#body.appendChild(container)
		shown.start()
		return instance
	}

	closeModal(instance: string): void {
		this.#modals.get(instance)?.remove()
		this.#modals.delete(instance)
	}

	receive(message: HostMessage): void {
		if (message.type === "leaf-shown") this.#leaves.get(message.id)?.shown.start()
		else if (message.type === "leaf-closed") this.#leafClosed(message.id)
	}

	/** The user closed a pane. A sidebar keeps its views, so a new pane waits there. */
	#leafClosed(id: string): void {
		const leaf = this.#leaves.get(id)
		if (!leaf) return
		this.#leaves.delete(id)
		leaf.element.remove()
		if (leaf.view.location !== "tab") this.#openLeaf(leaf.view)
	}

	close(): void {
		this.#leaves.clear()
		this.#modals.clear()
		this.#container.remove()
	}

	#show(view: ViewContribution, content: HTMLElement, state?: PluginViewState): ShownView {
		const frame = new DocumentFrame(this.#client, content, this.#host.report, (action, payload) =>
			shown.dispatch(action, payload),
		)
		const shown = new ShownView(this.#host, view, frame, state)
		return shown
	}

	#openLeaf(view: ViewContribution, target?: OpenTarget): string {
		const id = `view-${this.#nextId++}`
		const element = div("workspace-leaf-content", this.#container)
		const shown = this.#show(view, div("view-content", element))
		this.#leaves.set(id, { id, view, element, shown })
		this.#client.emit({
			type: "leaf-opened",
			leaf: {
				id,
				side: sides[view.location] ?? "main",
				viewType: view.id,
				title: view.label,
				icon: view.icon,
				node: element.$id,
				active: view.location === "tab",
				file: null,
				target,
			},
		})
		return id
	}
}
