import { createBoot, type PluginOptions } from "./boot"
import { type HostClient, HostError, isUnsupported } from "./client"
import { CSSStyleSheet, setHostSheets } from "./dom/cssom"
import type { HTMLElement, HTMLStyleElement } from "./dom/element"
import { Event } from "./dom/events"
import { installDomExtensions } from "./dom/extensions"
import { dispatchHostEvent } from "./dom/input"
import { type LayoutBox, setMeasure } from "./dom/layout"
import { layoutChanged, setLayoutObservation } from "./dom/layout-observers"
import { setObserverErrorReporter } from "./dom/observers"
import type { HostMessage } from "./host"
import { answer, createLifecycle, type Lifecycle, loadBundle } from "./lifecycle"
import { createRequire } from "./modules"
import { createProcess } from "./node/modules"
import { ObsidianRunner } from "./obsidian/runner"
import { createDocumentSurface } from "./pitaya/document-surface"
import { PitayaRunner } from "./pitaya/runner"
import { installLanguageExtensions } from "./prelude"
import type { PluginRunner } from "./runner"
import { defineGlobals } from "./web/scope"
import type { createTimers } from "./web/timers"
import { installWindow } from "./web/window"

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
	{ kind, manifest, platform, styles }: PluginOptions,
	reportError: (error: unknown) => void,
) {
	setObserverErrorReporter(reportError)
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
			: new PitayaRunner(
					client,
					manifest,
					createDocumentSurface(client, document.body as HTMLElement),
					reportError,
				)

	const lifecycle: Lifecycle = {
		...createLifecycle(runner),
		load: () => runner.load(loadBundle(client, requireModule)),
		enable: () => {
			if (styles) document.head.appendChild(ownSheet)
			return runner.enable()
		},
		disable: async () => {
			await runner.disable()
			ownSheet.remove()
		},
	}

	function mediaChanged(): void {
		for (const list of environment.mediaLists) list.dispatchEvent(new Event("change"))
	}

	function receive(message: HostMessage, body: ArrayBuffer | undefined): void {
		switch (message.type) {
			case "call":
				answer(client, lifecycle, message)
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

/** The guest of a computer: plugins of Pitaya and of Obsidian, with a document and Node. */
export default createBoot(startPlugin)
