import { HostClient } from "./client"
import { installDirectEval } from "./direct-eval"
import { setListenerErrorReporter } from "./dom/events"
import { describeFailure } from "./failure"
import type { BootOptions, Guest, GuestHost, HostMessage } from "./host"
import { setMissingReporter, takeLastMissing } from "./missing"
import { createTimers } from "./web/timers"
import { installWorker } from "./worker"

export type PluginOptions = Exclude<BootOptions, { kind: "worker" }>

export interface Receiver {
	receive(message: HostMessage, body: ArrayBuffer | undefined): void
}

type PluginStarter = (
	client: HostClient,
	timers: ReturnType<typeof createTimers>,
	options: PluginOptions,
	reportError: (error: unknown) => void,
) => Receiver

/** What every bundle of the guest starts with. `startPlugin` is where they differ. */
export function createBoot(startPlugin: PluginStarter) {
	return function boot(host: GuestHost, serializedOptions: string): Guest {
		const options: BootOptions = JSON.parse(serializedOptions)
		const { platform } = options
		const client = new HostClient(host)
		const reportError = (error: unknown) =>
			client.emit({ type: "error", failure: describeFailure(error) })
		setMissingReporter((name) => client.emit({ type: "missing-api", name }))
		setListenerErrorReporter(reportError)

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
}
