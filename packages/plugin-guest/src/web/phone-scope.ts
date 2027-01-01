import type { HostClient } from "../client"
import { Event, EventTarget } from "../dom/events"
import type { HostMessage, PlatformInfo } from "../host"
import { createFetch } from "./fetch"
import { MediaQueryList, type MediaState } from "./media"
import {
	defineGlobals,
	defineScopeHandlers,
	describeNavigator,
	installScope,
	reportingObject,
} from "./scope"
import { createSessionStorage, createStorage } from "./storage"
import type { createTimers } from "./timers"
import { URL } from "./url"
import { createWorkers } from "./worker"

/** The globals of a window without its document. */
export function installPhoneScope(
	client: HostClient,
	platform: PlatformInfo,
	timers: ReturnType<typeof createTimers>,
	reportError: (error: unknown) => void,
) {
	const target = new EventTarget()
	const media: MediaState = {
		darkMode: platform.darkMode,
		viewport: { ...platform.viewport },
		touch: true,
	}
	const mediaLists = new Set<MediaQueryList>()
	const openExternal = (url: string) => {
		client.call({ type: "open-external", url }).catch(reportError)
	}

	installScope(client, platform, timers, target)
	const workers = createWorkers(client, createFetch(client))
	defineGlobals({
		window: globalThis,
		self: globalThis,
		Worker: workers.Worker,
		navigator: reportingObject("navigator", {
			...describeNavigator(platform),
			maxTouchPoints: 5,
			cookieEnabled: false,
			clipboard: reportingObject("navigator.clipboard", {
				readText: () => client.call<string>({ type: "clipboard.read" }),
				writeText: (text: string) => client.call({ type: "clipboard.write", text: `${text}` }),
			}),
		}),
		location: new URL("app://pitaya.local/index.html"),
		localStorage: createStorage(client, "local:"),
		sessionStorage: createSessionStorage(),
		origin: "app://pitaya.local",
		isSecureContext: true,
		matchMedia(query: string) {
			const list = new MediaQueryList(`${query}`, media)
			mediaLists.add(list)
			return list
		},
		open(url?: string) {
			if (url) openExternal(`${url}`)
			return null
		},
	})
	for (const [name, read] of Object.entries({
		innerWidth: () => media.viewport.width,
		innerHeight: () => media.viewport.height,
		devicePixelRatio: () => media.viewport.pixelRatio,
	})) {
		Object.defineProperty(globalThis, name, { configurable: true, get: read })
	}
	defineScopeHandlers(target, ["error", "message", "offline", "online", "unhandledrejection"])

	function mediaChanged(): void {
		for (const list of mediaLists) list.dispatchEvent(new Event("change"))
	}

	return {
		receive(message: HostMessage, body: ArrayBuffer | undefined): void {
			switch (message.type) {
				case "message":
				case "worker-failed":
				case "worker-stopped":
					workers.receive(message, body)
					return
				case "theme":
					media.darkMode = message.darkMode
					mediaChanged()
					return
				case "viewport":
					media.viewport = message
					target.dispatchEvent(new Event("resize"))
					mediaChanged()
			}
		},
	}
}
