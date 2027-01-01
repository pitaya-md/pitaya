import { createBoot, type PluginOptions, type Receiver } from "./boot"
import type { HostClient } from "./client"
import type { HostMessage } from "./host"
import { answer, createLifecycle, type Lifecycle, loadBundle } from "./lifecycle"
import { missingApi } from "./missing"
import { DataSurface } from "./pitaya/data-surface"
import { createPitayaModule } from "./pitaya/module"
import { PitayaRunner } from "./pitaya/runner"
import { installLanguageExtensions } from "./prelude"
import { installPhoneScope } from "./web/phone-scope"
import type { createTimers } from "./web/timers"

function startPlugin(
	client: HostClient,
	timers: ReturnType<typeof createTimers>,
	{ kind, manifest, platform }: PluginOptions,
	reportError: (error: unknown) => void,
): Receiver {
	if (kind === "obsidian") throw new Error("Plugins of Obsidian do not run on phones")
	installLanguageExtensions()
	const scope = installPhoneScope(client, platform, timers, reportError)
	const surface = new DataSurface(client, platform)
	const runner = new PitayaRunner(client, manifest, surface, reportError)
	const pitaya = createPitayaModule()
	const requireModule = (id: string): unknown => {
		if (id === "@pitaya.md/api") return pitaya
		throw missingApi(`require("${id}")`)
	}
	const lifecycle: Lifecycle = {
		...createLifecycle(runner),
		load: () => runner.load(loadBundle(client, requireModule)),
		showView: ({ id, view, state }) =>
			surface.views.show(`${id}`, `${view}`, (state as Record<string, unknown>) ?? undefined),
		actInView: ({ id, action, payload }) => surface.views.act(`${id}`, `${action}`, payload),
		hideView: ({ id }) => surface.views.hide(`${id}`),
	}

	return {
		receive(message: HostMessage, body: ArrayBuffer | undefined): void {
			if (message.type === "call") {
				answer(client, lifecycle, message)
				return
			}
			scope.receive(message, body)
			runner.receive(message)
		},
	}
}

/** The guest of a phone: plugins of Pitaya, with the web's globals and no document. */
export default createBoot(startPlugin)
