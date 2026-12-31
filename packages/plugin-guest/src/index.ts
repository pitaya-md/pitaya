import type { MarkdownSemanticSurface } from "@pitaya.md/api"
import { HostClient, HostError, isUnsupported } from "./client"
import { installDirectEval } from "./direct-eval"
import { CSSStyleSheet, setHostSheets } from "./dom/cssom"
import type { HTMLElement, HTMLStyleElement } from "./dom/element"
import { Event, setListenerErrorReporter } from "./dom/events"
import { installDomExtensions } from "./dom/extensions"
import { dispatchHostEvent } from "./dom/input"
import { type LayoutBox, setMeasure } from "./dom/layout"
import { layoutChanged, setLayoutObservation } from "./dom/layout-observers"
import { setObserverErrorReporter } from "./dom/observers"
import { describeFailure } from "./failure"
import type { BootOptions, Guest, GuestHost, HostMessage } from "./host"
import { setMissingReporter, takeLastMissing } from "./missing"
import { createRequire } from "./modules"
import { createProcess } from "./node/modules"
import { ObsidianRunner } from "./obsidian/runner"
import type { SectionToRender } from "./obsidian/sections"
import { PitayaRunner } from "./pitaya/runner"
import { installLanguageExtensions } from "./prelude"
import type { PluginRunner } from "./runner"
import { defineGlobals } from "./web/scope"
import { createTimers } from "./web/timers"
import { installWindow } from "./web/window"
import { installWorker } from "./worker"

/** Starts the guest. The host evaluates the bundle and calls the function it returns. */
export default function boot(host: GuestHost, serializedOptions: string): Guest {
	const options: BootOptions = JSON.parse(serializedOptions)
	const { platform } = options
	const client = new HostClient(host)
	const reportError = (error: unknown) =>
		client.emit({ type: "error", failure: describeFailure(error) })
	setMissingReporter((name) => client.emit({ type: "missing-api", name }))
	setListenerErrorReporter(reportError)
	setObserverErrorReporter(reportError)

	installDirectEval()
	const timers = createTimers(host)
	const { receive } =
		options.kind === "worker"
			? installWorker(client, platform, timers, options)
			: startPlugin(client, timers, options, reportError)

	return {
		dispatch(message, body) {
			takeLastMissing()
			try {
				const parsed: HostMessage = JSON.parse(message)
				if (parsed.type === "reply") client.settle(parsed.id, parsed.result, body)
				else receive(parsed, body)
			} catch (error) {
				reportError(error)
			}
		},
		fireTimer(id) {
			takeLastMissing()
			try {
				timers.fire(id)
			} catch (error) {
				reportError(error)
			}
		},
		flush: () => client.flush(),
		reportError,
	}
}

/** What a plugin without the permission sees instead. */
function ifPermitted<Value>(read: () => Value, otherwise: Value): Value {
	try {
		return read()
	} catch (error) {
		if (error instanceof HostError && error.code === "permission-denied") return otherwise
		throw error
	}
}

function startPlugin(
	client: HostClient,
	timers: ReturnType<typeof createTimers>,
	{ kind, manifest, platform, styles }: Exclude<BootOptions, { kind: "worker" }>,
	reportError: (error: unknown) => void,
) {
	installLanguageExtensions()
	const environment = installWindow(client, platform, timers)
	const { document, media, workers } = environment
	installDomExtensions(document)
	setLayoutObservation(
		(isObserving) => client.emit({ type: "layout-observed", isObserving }),
		() => media.viewport,
		reportError,
	)
	setMeasure((nodes) => {
		try {
			return client.query<(LayoutBox | null)[]>({ type: "layout.boxes", nodes })
		} catch (error) {
			if (isUnsupported(error)) return null
			throw error
		}
	})

	const requireModule = createRequire(client, platform)
	defineGlobals({ require: requireModule })
	if (platform.formFactor === "desktop") {
		defineGlobals({
			process: createProcess(client, platform, requireModule),
			Buffer: (requireModule("buffer") as { Buffer: unknown }).Buffer,
			global: environment.window,
		})
	}

	const ownSheet = document.createElement("style")
	ownSheet.textContent = styles
	let hostSheets: CSSStyleSheet[] | null = null
	setHostSheets(() => {
		hostSheets ??= ifPermitted(() => client.query<string[]>({ type: "theme.sheets" }), []).map(
			(css) => {
				const element = document.createElement("style")
				element.textContent = css
				return new CSSStyleSheet({}, css, element as HTMLStyleElement)
			},
		)
		return hostSheets
	})

	const runner: PluginRunner =
		kind === "obsidian"
			? new ObsidianRunner(client, platform, manifest, document.body as HTMLElement, reportError)
			: new PitayaRunner(client, manifest, document.body as HTMLElement, reportError)

	async function load(): Promise<void> {
		const module: { exports: unknown } = { exports: {} }
		if (!client.host.loadPlugin) throw new Error("The host has no bundle for this plugin")
		client.host.loadPlugin()(module, module.exports, requireModule)
		await runner.load(module.exports)
	}

	const lifecycle: Record<string, (args: Record<string, unknown>) => unknown> = {
		load,
		enable: () => {
			if (styles) document.head.appendChild(ownSheet)
			return runner.enable()
		},
		openSettings: () => runner.openSettings(),
		closeSettings: () => runner.closeSettings(),
		disable: async () => {
			await runner.disable()
			ownSheet.remove()
		},
		openView: ({ viewType, state }) =>
			runner.openView(`${viewType}`, state as Record<string, unknown>),
		renderSection: ({ section }) => runner.renderSection(section as SectionToRender),
		releaseSection: ({ id }) => runner.releaseSection(id as number),
		suggest: ({ path }) => runner.suggest(`${path}`),
		chooseSuggestion: ({ index, from, to }) =>
			runner.chooseSuggestion(index as number, from as number, to as number),
		fileMenu: ({ path }) => runner.fileMenu(`${path}`),
		editorMenu: ({ path }) => runner.editorMenu(`${path}`),
		closeMenu: ({ id, chosen }) => runner.closeMenu(id as number, chosen as number | null),
		unavailableCommands: () => runner.unavailableCommands(),
		runCommand: ({ id, payload }) => runner.runCommand(`${id}`, payload),
		replaceTexts: ({ texts, surface }) =>
			runner.replaceTexts(texts as string[], surface as MarkdownSemanticSurface),
		findFolds: ({ path, text, fromLine }) =>
			runner.findFolds(`${path}`, `${text}`, fromLine as number),
		encodeProperty: ({ type, value }) => runner.encodeProperty(`${type}`, value),
		setSetting: ({ key, value }) => runner.setSetting(`${key}`, value),
	}

	async function answer({ id, method, args }: HostMessage & { type: "call" }): Promise<void> {
		try {
			const ok = (await lifecycle[method]?.(args)) ?? null
			client.emit({ type: "result", id, ok })
		} catch (error) {
			client.emit({ type: "result", id, error: describeFailure(error) })
		}
	}

	function mediaChanged(): void {
		for (const list of environment.mediaLists) list.dispatchEvent(new Event("change"))
	}

	function receive(message: HostMessage, body: ArrayBuffer | undefined): void {
		switch (message.type) {
			case "call":
				answer(message)
				return
			case "message":
			case "worker-failed":
			case "worker-stopped":
				workers.receive(message, body)
				return
			case "dom-event":
				dispatchHostEvent(message.event)
				return
			case "layout-changed":
				layoutChanged()
				return
			case "theme":
				media.darkMode = message.darkMode
				hostSheets = null
				mediaChanged()
				break
			case "viewport":
				media.viewport = message
				environment.dispatchEvent(new Event("resize"))
				mediaChanged()
		}
		runner.receive(message)
	}

	return { receive }
}
