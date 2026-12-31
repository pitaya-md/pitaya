import type { HostClient } from "../client"
import {
	CustomEvent,
	defineEventHandlers,
	ErrorEvent,
	Event,
	EventTarget,
	MessageEvent,
	ProgressEvent,
	PromiseRejectionEvent,
} from "../dom/events"
import { DOMException } from "../dom/exception"
import type { IntlHost, PlatformInfo } from "../host"
import { defineLazy } from "../lazy"
import { reportMissing } from "../missing"
import { AbortController, AbortSignal } from "./abort"
import { encodeHex } from "./binary"
import { Blob, File, FileReader } from "./blob"
import { structuredClone } from "./clone"
import { createConsole } from "./console"
import { CryptoKey, SubtleCrypto } from "./crypto"
import { createFetch, FormData, Headers, Request, Response } from "./fetch"
import { createIndexedDb } from "./indexed-db"
import { MessageChannel, MessagePort } from "./message-channel"
import type { createTimers } from "./timers"
import { URL, URLSearchParams } from "./url"

export function defineGlobals(members: Record<string, unknown>): void {
	for (const [name, value] of Object.entries(members)) {
		Object.defineProperty(globalThis, name, { value, configurable: true, writable: true })
	}
}

/** A plugin has one thread, so nobody else could see the memory that it shares. */
class OneThreadBuffer extends ArrayBuffer {}

/** WebKit has no `navigator.scheduling`, so plugins have to do without it on iOS. */
const optionalMembers = new Set(["navigator.scheduling"])

/** An object whose unknown members read as `undefined`, as in a browser, and are reported. */
export function reportingObject<Members extends object>(name: string, members: Members): Members {
	return new Proxy(members, {
		get(target, key) {
			if (!(key in target) && typeof key === "string" && key !== "then" && key !== "toJSON") {
				const member = `${name}.${key}`
				if (!optionalMembers.has(member)) reportMissing(member)
			}
			return Reflect.get(target, key)
		},
	})
}

const platformNames: Record<PlatformInfo["os"], { agent: string; platform: string }> = {
	macos: { agent: "Macintosh; Intel Mac OS X 10_15_7", platform: "MacIntel" },
	windows: { agent: "Windows NT 10.0; Win64; x64", platform: "Win32" },
	linux: { agent: "X11; Linux x86_64", platform: "Linux x86_64" },
	ios: { agent: "iPhone; CPU iPhone OS 18_0 like Mac OS X", platform: "iPhone" },
	android: { agent: "Linux; Android 15", platform: "Linux armv8l" },
}

const streamClasses = [
	"ByteLengthQueuingStrategy",
	"CountQueuingStrategy",
	"ReadableByteStreamController",
	"ReadableStream",
	"ReadableStreamBYOBReader",
	"ReadableStreamBYOBRequest",
	"ReadableStreamDefaultController",
	"ReadableStreamDefaultReader",
	"TransformStream",
	"TransformStreamDefaultController",
	"WritableStream",
	"WritableStreamDefaultController",
	"WritableStreamDefaultWriter",
]

/** `Intl` and the methods that need it bring in the locale data when they are first used. */
function installLazyIntl(host: IntlHost, timeZone: string): void {
	const install = () => host.load()(host, timeZone)
	const methods: [object, string][] = [
		[String.prototype, "localeCompare"],
		[Number.prototype, "toLocaleString"],
		[BigInt.prototype, "toLocaleString"],
		[Date.prototype, "toLocaleString"],
		[Date.prototype, "toLocaleDateString"],
		[Date.prototype, "toLocaleTimeString"],
	]
	defineLazy(globalThis, "Intl", install)
	for (const [prototype, name] of methods) {
		Object.defineProperty(prototype, name, {
			configurable: true,
			writable: true,
			value(this: unknown, ...args: unknown[]) {
				Reflect.get(globalThis, "Intl")
				return Reflect.apply(Reflect.get(prototype, name) as () => unknown, this, args)
			},
		})
	}
}

export function describeNavigator(platform: PlatformInfo): Record<string, unknown> {
	const names = platformNames[platform.os]
	return {
		userAgent: `Mozilla/5.0 (${names.agent}) AppleWebKit/537.36 (KHTML, like Gecko) Pitaya/${platform.appVersion}`,
		appVersion: `5.0 (${names.agent})`,
		appName: "Netscape",
		product: "Gecko",
		vendor: "Pitaya",
		platform: names.platform,
		language: platform.language,
		languages: [platform.language],
		onLine: true,
		hardwareConcurrency: 4,
	}
}

/** Defines `onmessage` and the like as globals that listen on `target`. */
export function defineScopeHandlers(target: EventTarget, types: readonly string[]): void {
	const handlers = {}
	defineEventHandlers(handlers, types)
	for (const [name, descriptor] of Object.entries(Object.getOwnPropertyDescriptors(handlers))) {
		const { get, set } = descriptor as PropertyDescriptor
		Object.defineProperty(globalThis, name, {
			configurable: true,
			get: () => get?.call(target),
			set: (value) => set?.call(target, value),
		})
	}
}

/** What windows and workers have in common. `target` receives the scope's own events. */
export function installScope(
	client: HostClient,
	platform: PlatformInfo,
	timers: ReturnType<typeof createTimers>,
	target: EventTarget,
): void {
	const { host } = client
	const loadTime = host.now()
	const performance = reportingObject("performance", {
		timeOrigin: Date.now() - loadTime,
		now: () => host.now(),
		mark: (name: string) => ({ name, startTime: host.now(), duration: 0, entryType: "mark" }),
		measure: (name: string) => ({ name, startTime: host.now(), duration: 0, entryType: "measure" }),
		clearMarks(): void {},
		clearMeasures(): void {},
	})

	const crypto = reportingObject("crypto", {
		subtle: new SubtleCrypto(host),
		getRandomValues<View extends ArrayBufferView>(view: View): View {
			const bytes = new Uint8Array(host.randomBytes(view.byteLength))
			new Uint8Array(view.buffer as ArrayBuffer, view.byteOffset, view.byteLength).set(bytes)
			return view
		},
		randomUUID(): string {
			const bytes = new Uint8Array(host.randomBytes(16))
			bytes[6] = ((bytes[6] as number) & 0x0f) | 0x40
			bytes[8] = ((bytes[8] as number) & 0x3f) | 0x80
			const text = encodeHex(bytes)
			return [
				text.slice(0, 8),
				text.slice(8, 12),
				text.slice(12, 16),
				text.slice(16, 20),
				text.slice(20),
			].join("-")
		},
	})

	defineGlobals({
		...timers.globals,
		Event,
		CustomEvent,
		ErrorEvent,
		MessageEvent,
		ProgressEvent,
		PromiseRejectionEvent,
		EventTarget,
		CryptoKey,
		DOMException,
		SubtleCrypto,
		AbortController,
		AbortSignal,
		Blob,
		File,
		FileReader,
		FormData,
		Headers,
		Request,
		Response,
		URL,
		URLSearchParams,
		structuredClone,
		...createIndexedDb(client, timers),
		MessageChannel,
		MessagePort,
		performance,
		crypto,
		console: createConsole(client),
		fetch: createFetch(client),
		addEventListener: target.addEventListener.bind(target),
		removeEventListener: target.removeEventListener.bind(target),
		dispatchEvent: target.dispatchEvent.bind(target),
	})
	for (const name of streamClasses) {
		defineLazy(
			globalThis,
			name,
			() => (require("web-streams-polyfill") as Record<string, unknown>)[name],
		)
	}
	if (!("SharedArrayBuffer" in globalThis)) defineGlobals({ SharedArrayBuffer: OneThreadBuffer })
	if (!("WebAssembly" in globalThis)) {
		defineLazy(globalThis, "WebAssembly", () => {
			return (require("./webassembly") as typeof import("./webassembly")).WebAssembly
		})
	}
	const { intl } = host
	if (intl && !("Intl" in globalThis)) installLazyIntl(intl, platform.timeZone)
}
