import type {
	ModalOpenOptions,
	PluginDefinition,
	PluginManifest,
	PluginViewState,
} from "@pitaya.md/api"
import { type HostClient, HostError } from "../client"
import type { HostMessage, OpenTarget, PlatformInfo, ViewContent } from "../host"
import { ShownView, type ViewContribution, type ViewHost, viewsOf } from "./shown-view"
import type { StatusItem, StatusItems, Surface, Views } from "./surface"

/** The views of a plugin as data. The application says which are on the screen, and draws them. */
class DataViews implements Views {
	readonly #client: HostClient
	readonly #host: ViewHost
	readonly #shown = new Map<string, ShownView>()
	#nextModal = 1

	constructor(client: HostClient, host: ViewHost) {
		this.#client = client
		this.#host = host
	}

	add(): void {}

	/** The application answers with `show` once it has a place for the view. */
	open(id: string, target?: OpenTarget): string {
		const view = this.#find(id)
		if (view.location === "modal") return this.openModal(id) ?? ""
		this.#client.emit({ type: "view-requested", view: id, target })
		return ""
	}

	openModal(id: string, options: ModalOpenOptions = {}): string | null {
		const { manifest } = this.#host.definition
		const view = viewsOf(this.#host.definition).find((view) => view.id === id)
		if (view?.location !== "modal") return null
		const instance = `${manifest.id}:modal-${this.#nextModal++}`
		const title = options.title ?? view.label
		this.#client.emit({ type: "modal-opened", id: instance, view: id, title })
		this.#start(instance, view, options.initialState)
		return instance
	}

	closeModal(instance: string): void {
		if (this.#shown.delete(instance)) this.#client.emit({ type: "view-closed", id: instance })
	}

	show(instance: string, id: string, state?: PluginViewState): void {
		if (this.#shown.has(instance)) throw new Error(`The view "${instance}" is already open`)
		this.#start(instance, this.#find(id), state)
	}

	/** An action can arrive after the plugin closed its view. */
	act(instance: string, action: string, payload: unknown): void {
		this.#shown.get(instance)?.dispatch(action, payload)
	}

	hide(instance: string): void {
		this.#shown.delete(instance)
	}

	receive(_message: HostMessage): void {}

	close(): void {
		for (const instance of this.#shown.keys()) this.closeModal(instance)
	}

	#find(id: string): ViewContribution {
		const view = viewsOf(this.#host.definition).find((view) => view.id === id)
		if (!view) throw new Error(`The plugin has no view "${id}"`)
		return view
	}

	#start(instance: string, view: ViewContribution, state?: PluginViewState): void {
		const send = (content: ViewContent) => {
			if (this.#shown.get(instance) !== shown) return
			this.#client.emit({ type: "view-changed", id: instance, content })
		}
		const frame = {
			showLoading: () => send({ status: "loading" }),
			show: (descriptor: unknown) => send({ status: "ready", descriptor }),
			showFailure: (message: string) => send({ status: "failed", message }),
		}
		const shown = new ShownView(this.#host, view, frame, state)
		this.#shown.set(instance, shown)
		shown.start()
	}
}

/** The items that show right now, each time that a setting changes which ones. */
class DataStatusItems implements StatusItems {
	readonly #client: HostClient
	readonly #items: readonly StatusItem[]
	#sent = "[]"

	constructor(client: HostClient, items: readonly StatusItem[], settings: Record<string, unknown>) {
		this.#client = client
		this.#items = items
		this.follow(settings)
	}

	follow(settings: Record<string, unknown>): void {
		this.#send(this.#items.filter(({ when }) => !when || settings[when] === true))
	}

	close(): void {
		this.#send([])
	}

	#send(shown: readonly StatusItem[]): void {
		const items = shown.map(({ id, position, text, icon, tooltip, command }) => ({
			id,
			side: position,
			text,
			icon,
			tooltip,
			command,
		}))
		const sent = JSON.stringify(items)
		if (sent === this.#sent) return
		this.#sent = sent
		this.#client.emit({ type: "status-items-changed", items })
	}
}

/** A phone has no document. It gets what to draw as data, and draws it with its own controls. */
export class DataSurface implements Surface {
	readonly #client: HostClient
	readonly #platform: PlatformInfo
	#views: DataViews | null = null

	constructor(client: HostClient, platform: PlatformInfo) {
		this.#client = client
		this.#platform = platform
	}

	get views(): DataViews {
		if (!this.#views) throw new Error("The plugin is not enabled")
		return this.#views
	}

	describe({ contributes }: PluginDefinition): Record<string, unknown> {
		const { views = [], sidebarItems = [] } = contributes ?? {}
		return {
			views: views.map(({ id, label, icon, location }) => ({ id, label, icon, location })),
			sidebarItems: sidebarItems.map(({ id, label, icon, view }) => ({ id, label, icon, view })),
		}
	}

	createViews(host: ViewHost): Views {
		this.#views = new DataViews(this.#client, host)
		return this.#views
	}

	createStatusItems(
		_definition: PluginDefinition,
		items: readonly StatusItem[],
		settings: Record<string, unknown>,
	): StatusItems {
		return new DataStatusItems(this.#client, items, settings)
	}

	getVaultPath({ permissions }: PluginManifest): string | null {
		if (permissions?.includes("vault:read")) return this.#platform.vaultPath
		throw new HostError({ code: "permission-denied", message: "The plugin needs vault:read" })
	}
}
