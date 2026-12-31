import type {
	ModalOpenOptions,
	PluginContext,
	PluginContributions,
	PluginDefinition,
	PluginImplementation,
	PluginViewHandlers,
	PluginViewState,
	ViewDescriptor,
} from "@pitaya.md/api"
import type { HostClient } from "../client"
import type { Element, HTMLElement } from "../dom/element"
import { createHtml } from "../dom/extensions"
import type { Node } from "../dom/node"
import type { LeafSide, OpenTarget } from "../host"
import { setTooltip } from "../obsidian/icons"
import { sanitizeHTMLToDom } from "../obsidian/markdown"
import { patch } from "./view-elements"
import { toElements } from "./view-nodes"

type ViewContribution = NonNullable<PluginContributions<never, string, string>["views"]>[number]
type Handlers = Partial<PluginViewHandlers<PluginContext>>

export interface ViewHost {
	client: HostClient
	definition: PluginDefinition
	body: HTMLElement
	context(): PluginContext
	activate(): Promise<PluginImplementation>
	report(error: unknown): void
}

const sides: Record<string, LeafSide> = {
	tab: "main",
	"sidebar-left": "left",
	"sidebar-right": "right",
}

function div(cls: string, parent: Node | null = null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

/** A view on the screen, with the state that `reduce` gives it. */
class ShownView {
	readonly #host: ViewHost
	readonly #view: ViewContribution
	readonly #content: HTMLElement
	#handlers: Handlers | null
	#state: PluginViewState
	#started = false

	constructor(
		host: ViewHost,
		view: ViewContribution,
		content: HTMLElement,
		state?: PluginViewState,
	) {
		this.#host = host
		this.#view = view
		this.#content = content
		this.#content.classList.add("view-root")
		this.#handlers = view.render ? (view as Handlers) : null
		this.#state = state ?? view.initialState ?? {}
	}

	start(): void {
		if (this.#started) return
		this.#started = true
		this.#render()
		this.#activate().catch((error) => this.#fail(error))
	}

	async #activate(): Promise<void> {
		const implementation = await this.#host.activate()
		if (this.#handlers) return
		const handlers = implementation.views?.[this.#view.id]
		if (!handlers) throw new Error(`The plugin has no code for the view "${this.#view.id}"`)
		this.#handlers = handlers as Handlers
		this.#render()
	}

	#render(): void {
		try {
			const descriptor: ViewDescriptor = this.#handlers
				? (this.#handlers.render?.(this.#state, this.#host.context()) ?? [])
				: { type: "text", tone: "muted", value: "Loading…" }
			this.#show(descriptor)
		} catch (error) {
			this.#fail(error)
		}
	}

	#show(descriptor: ViewDescriptor): void {
		const elements = toElements(descriptor, (action, payload) => this.#dispatch(action, payload))
		patch(this.#content, elements, (markdown, into) => this.#renderMarkdown(markdown, into))
	}

	#fail(error: unknown): void {
		this.#host.report(error)
		const message = error instanceof Error ? error.message : `${error}`
		this.#show({ type: "alert", tone: "danger", title: "This view crashed", message })
	}

	#dispatch(action: string, payload: unknown): void {
		const { reduce, onAction } = this.#handlers ?? {}
		try {
			this.#state = reduce?.(this.#state, action, payload) ?? this.#state
			this.#render()
			Promise.resolve(onAction?.(this.#host.context(), action, payload, this.#state)).catch(
				this.#host.report,
			)
		} catch (error) {
			this.#host.report(error)
		}
	}

	#renderMarkdown(markdown: string, into: Element): void {
		into.setAttribute("data-source", markdown)
		this.#host.client
			.call<string>({ type: "markdown.render", markdown, sourcePath: "" })
			.then((html) => {
				if (into.getAttribute("data-source") === markdown) {
					into.replaceChildren(sanitizeHTMLToDom(html))
				}
			})
			.catch(this.#host.report)
	}
}

interface Leaf {
	id: string
	view: ViewContribution
	element: HTMLElement
	shown: ShownView
}

/** The views of a plugin in tabs, sidebars and dialogs. */
export class PitayaViews {
	readonly #host: ViewHost
	readonly #container: HTMLElement
	readonly #leaves = new Map<string, Leaf>()
	readonly #modals = new Map<string, HTMLElement>()
	#nextId = 1

	constructor(host: ViewHost) {
		this.#host = host
		this.#container = div("app-container", host.body)
	}

	get #views(): readonly ViewContribution[] {
		return (this.#host.definition.contributes?.views ?? []) as readonly ViewContribution[]
	}

	/** Tells the host about the views. No code of the plugin runs before one is on the screen. */
	add(): void {
		for (const view of this.#views) {
			if (view.location === "tab") this.#host.client.emit({ type: "view-added", viewType: view.id })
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
		this.#host.client.emit({ type: "leaf-revealed", id: leaf })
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
		const shown = new ShownView(this.#host, view, div("modal-content", modal), options.initialState)
		this.#modals.set(instance, container)
		this.#host.body.appendChild(container)
		shown.start()
		return instance
	}

	closeModal(instance: string): void {
		this.#modals.get(instance)?.remove()
		this.#modals.delete(instance)
	}

	leafShown(id: string): void {
		this.#leaves.get(id)?.shown.start()
	}

	/** The user closed a pane. A sidebar keeps its views, so a new pane waits there. */
	leafClosed(id: string): void {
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

	#openLeaf(view: ViewContribution, target?: OpenTarget): string {
		const id = `view-${this.#nextId++}`
		const element = div("workspace-leaf-content", this.#container)
		const shown = new ShownView(this.#host, view, div("view-content", element))
		this.#leaves.set(id, { id, view, element, shown })
		this.#host.client.emit({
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
