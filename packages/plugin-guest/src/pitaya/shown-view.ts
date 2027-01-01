import type {
	PluginContext,
	PluginContributions,
	PluginDefinition,
	PluginImplementation,
	PluginViewHandlers,
	PluginViewState,
	ViewDescriptor,
} from "@pitaya.md/api"

export type ViewContribution = NonNullable<
	PluginContributions<never, string, string>["views"]
>[number]
type Handlers = Partial<PluginViewHandlers<PluginContext>>

export interface ViewHost {
	definition: PluginDefinition
	context(): PluginContext
	activate(): Promise<PluginImplementation>
	report(error: unknown): void
}

/** Where a view shows: as elements on a computer, as data on a phone. */
export interface ViewFrame {
	showLoading(): void
	show(descriptor: ViewDescriptor): void
	showFailure(message: string): void
}

export function viewsOf(definition: PluginDefinition): readonly ViewContribution[] {
	return (definition.contributes?.views ?? []) as readonly ViewContribution[]
}

/** A view on the screen, with the state that `reduce` gives it. */
export class ShownView {
	readonly #host: ViewHost
	readonly #view: ViewContribution
	readonly #frame: ViewFrame
	#handlers: Handlers | null
	#state: PluginViewState
	#started = false

	constructor(host: ViewHost, view: ViewContribution, frame: ViewFrame, state?: PluginViewState) {
		this.#host = host
		this.#view = view
		this.#frame = frame
		this.#handlers = view.render ? (view as Handlers) : null
		this.#state = state ?? view.initialState ?? {}
	}

	start(): void {
		if (this.#started) return
		this.#started = true
		this.#render()
		this.#activate().catch((error) => this.#fail(error))
	}

	dispatch(action: string, payload: unknown): void {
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

	async #activate(): Promise<void> {
		const implementation = await this.#host.activate()
		if (this.#handlers) return
		const handlers = implementation.views?.[this.#view.id]
		if (!handlers) throw new Error(`The plugin has no code for the view "${this.#view.id}"`)
		this.#handlers = handlers as Handlers
		this.#render()
	}

	#render(): void {
		if (!this.#handlers) {
			this.#frame.showLoading()
			return
		}
		try {
			this.#frame.show(this.#handlers.render?.(this.#state, this.#host.context()) ?? [])
		} catch (error) {
			this.#fail(error)
		}
	}

	#fail(error: unknown): void {
		this.#host.report(error)
		this.#frame.showFailure(error instanceof Error ? error.message : `${error}`)
	}
}
