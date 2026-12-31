import type { HostClient } from "../client"
import type { PlatformInfo } from "../host"
import { partialModule } from "../missing"
import { vaultPathOf } from "../obsidian/paths"
import { type BufferConstructor, createNodeCrypto } from "../web/crypto"
import { URL, URLSearchParams } from "../web/url"
import { createAsyncHooks } from "./async-hooks"
import { createElectron } from "./electron"

const systems: Record<PlatformInfo["os"], { platform: string; type: string }> = {
	macos: { platform: "darwin", type: "Darwin" },
	windows: { platform: "win32", type: "Windows_NT" },
	linux: { platform: "linux", type: "Linux" },
	ios: { platform: "ios", type: "Darwin" },
	android: { platform: "android", type: "Linux" },
}

const accessModes = { F_OK: 0, X_OK: 1, W_OK: 2, R_OK: 4, O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2 }

const darwinFlags = {
	O_NONBLOCK: 0x4,
	O_APPEND: 0x8,
	O_NOFOLLOW: 0x100,
	O_CREAT: 0x200,
	O_TRUNC: 0x400,
	O_EXCL: 0x800,
	O_DIRECTORY: 0x100000,
}
const linuxFlags = {
	O_CREAT: 0o100,
	O_EXCL: 0o200,
	O_TRUNC: 0o1000,
	O_APPEND: 0o2000,
	O_NONBLOCK: 0o4000,
	O_DIRECTORY: 0o200000,
	O_NOFOLLOW: 0o400000,
}
const windowsFlags = { O_APPEND: 0x8, O_CREAT: 0x100, O_TRUNC: 0x200, O_EXCL: 0x400 }

/** Plugins combine them as they load. */
const openFlags: Record<PlatformInfo["os"], Record<string, number>> = {
	macos: darwinFlags,
	ios: darwinFlags,
	linux: linuxFlags,
	android: linuxFlags,
	windows: windowsFlags,
}

/** Modules that need the operating system. Their members throw by name when a plugin uses them. */
const systemModules = [
	"child_process",
	"cluster",
	"constants",
	"dgram",
	"dns",
	"fs",
	"fs/promises",
	"http",
	"http2",
	"https",
	"inspector",
	"module",
	"net",
	"perf_hooks",
	"readline",
	"tls",
	"tty",
	"v8",
	"vm",
	"worker_threads",
	"zlib",
]

interface EmitterClass {
	defaultMaxListeners: number
}

interface EmitterTarget {
	setMaxListeners?(count: number): void
}

/** The package has every member of Node's module but this one. */
function loadEvents(): unknown {
	const EventEmitter = require("events") as EmitterClass
	return Object.assign(EventEmitter, {
		setMaxListeners(count: number, ...targets: EmitterTarget[]): void {
			if (targets.length === 0) EventEmitter.defaultMaxListeners = count
			for (const target of targets) target.setMaxListeners?.(count)
		},
	})
}

const httpMethods =
	"ACL BIND CHECKOUT CONNECT COPY DELETE GET HEAD LINK LOCK M-SEARCH MERGE MKACTIVITY MKCALENDAR MKCOL MOVE NOTIFY OPTIONS PATCH POST PROPFIND PROPPATCH PURGE PUT QUERY REBIND REPORT SEARCH SOURCE SUBSCRIBE TRACE UNBIND UNLINK UNLOCK UNSUBSCRIBE".split(
		" ",
	)

const pureModules: Record<string, () => unknown> = {
	assert: () => require("assert"),
	buffer: () => require("buffer"),
	events: loadEvents,
	path: () => require("path-browserify"),
	punycode: () => require("punycode/"),
	querystring: () => require("querystring-es3"),
	stream: () => require("stream-browserify"),
	string_decoder: () => require("string_decoder/"),
	timers: () => ({
		setTimeout,
		clearTimeout,
		setInterval,
		clearInterval,
		setImmediate,
		clearImmediate,
	}),
	"timers/promises": () => ({
		setTimeout: (delay?: number, value?: unknown) =>
			new Promise((resolve) => setTimeout(() => resolve(value), delay)),
		setImmediate: (value?: unknown) =>
			new Promise((resolve) => setTimeout(() => resolve(value), 0)),
	}),
	url: () => ({ ...(require("url/") as object), URL, URLSearchParams }),
	util: () => ({ ...(require("util/") as object), TextDecoder, TextEncoder }),
}

function lazily(name: string, load: () => unknown): () => unknown {
	return () => {
		const module = load() as { default?: object }
		return typeof module === "function"
			? module
			: partialModule(name, (module.default ?? module) as object)
	}
}

/** The parts of Node that Obsidian's desktop app gives to plugins. */
export function createNodeModules(
	client: HostClient,
	platform: PlatformInfo,
): Record<string, () => unknown> {
	const system = systems[platform.os]
	const factories: Record<string, () => unknown> = {
		crypto: () =>
			partialModule("crypto", {
				...createNodeCrypto(client.host, (require("buffer") as BufferModule).Buffer),
				webcrypto: globalThis.crypto,
				randomUUID: () => globalThis.crypto.randomUUID(),
			}),
		os: () =>
			partialModule("os", {
				platform: () => system.platform,
				type: () => system.type,
				arch: () => architecture(platform),
				EOL: platform.os === "windows" ? "\r\n" : "\n",
				/** Plugins do not learn where the user's folder is. */
				homedir: () => (platform.os === "windows" ? "C:\\" : "/"),
				tmpdir: () => (platform.os === "windows" ? "C:\\Windows\\Temp" : "/tmp"),
				cpus: () =>
					Array.from({ length: navigator.hardwareConcurrency }, () =>
						partialModule("os.cpus()[]", {}),
					),
			}),
		process: () => (globalThis as unknown as { process: object }).process,
	}
	for (const [name, load] of Object.entries(pureModules)) factories[name] = lazily(name, load)
	for (const name of systemModules) factories[name] = () => partialModule(name, {})
	/** Plugins look for hard links to learn whether they can use the disk without the vault. */
	factories["fs/promises"] = () => partialModule("fs/promises", { link: undefined })
	factories.fs = () =>
		partialModule("fs", {
			constants: partialModule("fs.constants", { ...accessModes, ...openFlags[platform.os] }),
			/** Node says no as well about what it is not allowed to see. */
			existsSync(path: unknown): boolean {
				const inVault = vaultPathOf(`${path}`, platform.vaultPath)
				return inVault !== null && !!globalThis.app?.vault.getAbstractFileByPath(inVault)
			},
		})
	factories["original-fs"] = factories.fs
	factories.async_hooks = createAsyncHooks
	factories.console = () => (globalThis as unknown as { console: object }).console
	factories.tty = () => partialModule("tty", { isatty: () => false })
	factories.electron = () => createElectron(client, platform, 'require("electron")')
	factories.http = () => partialModule("http", { METHODS: httpMethods })
	return factories
}

/** The names that Node uses. */
function architecture({ architecture }: PlatformInfo): string {
	return { aarch64: "arm64", x86_64: "x64", x86: "ia32" }[architecture] ?? architecture
}

declare const navigator: { hardwareConcurrency: number }

interface BufferModule {
	Buffer: BufferConstructor
}

declare global {
	var crypto: { randomUUID(): string }
	var app: { vault: { getAbstractFileByPath(path: string): unknown } } | undefined
}

export function createProcess(
	client: HostClient,
	platform: PlatformInfo,
	getBuiltinModule: (id: string) => unknown,
): object {
	return partialModule("process", {
		platform: systems[platform.os].platform,
		arch: architecture(platform),
		browser: undefined,
		binding: undefined,
		env: {},
		argv: [],
		type: "renderer",
		getBuiltinModule,
		versions: {},
		cwd: () => "/",
		umask: () => 0o22,
		stdout: partialModule("process.stdout", { isTTY: false }),
		version: "",
		nextTick: (callback: (...args: unknown[]) => void, ...args: unknown[]) =>
			queueMicrotask(() => callback(...args)),
		hrtime: Object.assign(
			(previous: [number, number] = [0, 0]) => {
				const now = client.host.now()
				return [Math.floor(now / 1_000) - previous[0], (now % 1_000) * 1e6 - previous[1]]
			},
			{ bigint: () => BigInt(Math.round(client.host.now() * 1e6)) },
		),
		on(): void {},
		once(): void {},
		off(): void {},
		removeListener(): void {},
	})
}
