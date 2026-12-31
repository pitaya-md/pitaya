import type { i18n } from "i18next"
import moment from "moment"
import { getCurrentDocument } from "../dom/node"
import { defineLazy } from "../lazy"
import { reportMissing } from "../missing"
import { createElectron } from "../node/electron"
import type { App } from "./app"

interface VimModule {
	CodeMirror: object
	Vim: object
}

function reported<Value>(api: string, load: () => Value): () => Value {
	return () => {
		reportMissing(api)
		return load()
	}
}

/** CodeMirror 5 modes, which run here and do not reach the host's editor. */
function legacyModes(): unknown {
	const codeMirror = require("codemirror5/lib/codemirror.js")
	require("codemirror5/addon/mode/overlay.js")
	require("codemirror5/addon/mode/simple.js")
	require("codemirror5/addon/runmode/runmode.js")
	require("codemirror5/mode/meta.js")
	require("codemirror5/mode/clike/clike.js")
	require("codemirror5/mode/css/css.js")
	require("codemirror5/mode/htmlmixed/htmlmixed.js")
	require("codemirror5/mode/javascript/javascript.js")
	require("codemirror5/mode/jsx/jsx.js")
	require("codemirror5/mode/markdown/markdown.js")
	require("codemirror5/mode/python/python.js")
	require("codemirror5/mode/shell/shell.js")
	require("codemirror5/mode/xml/xml.js")
	require("codemirror5/mode/yaml/yaml.js")
	return codeMirror
}

/** What Obsidian puts on `window` for plugins beyond the web platform. */
export function installObsidianGlobals(app: App): void {
	const members: Record<string, unknown> = {
		app,
		moment,
		sleep: (delay: number) => new Promise<void>((resolve) => setTimeout(resolve, delay)),
		nextFrame: () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
		ready: (callback: () => unknown) => void callback(),
		isBoolean: (value: unknown) => typeof value === "boolean",
		fish: (selector: string) => getCurrentDocument().querySelector(selector),
		fishAll: (selector: string) => [...getCurrentDocument().querySelectorAll(selector)],
	}
	for (const [name, value] of Object.entries(members)) {
		Object.defineProperty(globalThis, name, { value, configurable: true, writable: true })
	}
	defineLazy(
		globalThis,
		"CodeMirror",
		reported("window.CodeMirror (its modes do not reach the host's editor)", legacyModes),
	)
	defineLazy(
		globalThis,
		"CodeMirrorAdapter",
		reported("window.CodeMirrorAdapter (Vim mode does not reach the host's editor)", () => {
			const { CodeMirror, Vim } = require("@replit/codemirror-vim") as VimModule
			return Object.assign(CodeMirror, { Vim })
		}),
	)
	defineLazy(globalThis, "i18next", () => {
		const i18next = require("i18next") as i18n
		i18next.init({
			lng: app.$platform.language,
			initAsync: false,
			resources: {},
			parseMissingKeyHandler(key) {
				reportMissing(`i18next.t("${key}") (a text of the application)`)
				return key
			},
		})
		return i18next
	})
	if (!app.isMobile) {
		defineLazy(globalThis, "electron", () =>
			createElectron(app.$client, app.$platform, "window.electron"),
		)
	}
}
