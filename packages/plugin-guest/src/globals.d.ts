/** What the Hermes engine itself defines beyond ECMAScript. */
declare function queueMicrotask(callback: () => void): void
declare function atob(data: string): string
declare function btoa(data: string): string

declare class TextEncoder {
	encode(text?: string): Uint8Array<ArrayBuffer>
}

declare class TextDecoder {
	constructor(encoding?: string, options?: { fatal?: boolean })
	decode(bytes?: ArrayBuffer | ArrayBufferView): string
}

/** Bun's bundler turns this into a module that is evaluated on first use. */
declare function require(id: string): unknown

/** Installed by `web/window.ts` before any other module schedules work. */
declare function setTimeout(callback: () => void, delay?: number): number
declare function clearTimeout(id: number | null | undefined): void
declare function setInterval(callback: () => void, delay?: number): number
declare function clearInterval(id: number | null | undefined): void
declare function setImmediate(callback: () => void): number
declare function clearImmediate(id: number | null | undefined): void
declare const performance: { now(): number }
declare function requestAnimationFrame(callback: (time: number) => void): number

declare module "whatwg-url-without-unicode" {
	export class URLSearchParams {
		constructor(init?: string | Record<string, string> | Iterable<[string, string]>)
		append(name: string, value: string): void
		get(name: string): string | null
		set(name: string, value: string): void
		toString(): string
		[Symbol.iterator](): IterableIterator<[string, string]>
	}
	export class URL {
		constructor(url: string, base?: string | URL)
		href: string
		readonly origin: string
		protocol: string
		host: string
		hostname: string
		port: string
		pathname: string
		search: string
		hash: string
		readonly searchParams: URLSearchParams
		toString(): string
	}
}
