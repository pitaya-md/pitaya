import type { HostClient } from "./client"
import { EventTarget, MessageEvent } from "./dom/events"
import { DOMException } from "./dom/exception"
import type { HostMessage, PlatformInfo } from "./host"
import { reportMissing } from "./missing"
import { deserialize, serializeMessage, type TransferOptions } from "./web/clone"
import {
	defineGlobals,
	defineScopeHandlers,
	describeNavigator,
	installScope,
	reportingObject,
} from "./web/scope"
import type { createTimers } from "./web/timers"
import { objectForUrl, URL } from "./web/url"

/** The id under which a worker knows the runtime that started it. */
const OWNER = 0

/** Turns this runtime into a dedicated worker's scope: the web's globals without a document. */
export function installWorker(
	client: HostClient,
	platform: PlatformInfo,
	timers: ReturnType<typeof createTimers>,
	{ name, url }: { name: string; url: string },
) {
	const target = new EventTarget()

	// biome-ignore lint/complexity/noStaticOnlyClass: `instanceof` needs a constructor
	class WorkerGlobalScope {
		static [Symbol.hasInstance](value: unknown): boolean {
			return value === globalThis
		}
	}
	class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}

	installScope(client, platform, timers, target)
	defineGlobals({
		self: globalThis,
		name,
		location: new URL(url),
		navigator: reportingObject("navigator", describeNavigator(platform)),
		isSecureContext: true,
		origin: "app://pitaya.local",
		WorkerGlobalScope,
		DedicatedWorkerGlobalScope,
		postMessage: (value: unknown, options?: Iterable<unknown> | TransferOptions) =>
			client.host.postMessage(OWNER, serializeMessage(value, options)),
		close: () => client.emit({ type: "close" }),
		importScripts(...urls: unknown[]): void {
			for (const address of urls) {
				const object = objectForUrl(`${address}`)
				if (!object) {
					reportMissing("importScripts (only blob URLs that the worker made)")
					throw new DOMException(`"${address}" cannot be loaded`, "NetworkError")
				}
				client.host.evaluate(new TextDecoder().decode(object.$bytes), `${address}`)
			}
		},
	})
	defineScopeHandlers(target, ["error", "message", "messageerror", "unhandledrejection"])

	return {
		receive(message: HostMessage, body: ArrayBuffer | undefined): void {
			if (message.type === "run-script") client.host.evaluate(message.source, message.url)
			else if (message.type === "message" && body) {
				target.dispatchEvent(new MessageEvent("message", { data: deserialize(body) }))
			}
		},
	}
}
