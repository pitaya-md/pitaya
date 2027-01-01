import { definePlugin } from "@pitaya.md/api"
import { beforeEach, describe, expect, it, vi } from "vitest"
import type { PluginHostServices } from "./pluginContext"
import { createPluginHost, type PluginHost } from "./pluginHost"
import { resetPluginStore, usePluginStore } from "./pluginStore"

const testState = vi.hoisted(() => ({
	files: new Map<string, string>(),
	dirs: new Map<string, { path: string; name: string; isDir: boolean }[]>(),
	styles: new Map<string, string | null>(),
	blocked: new Map<string, string>(),
	platform: {
		fs: {
			listDir: vi.fn(async (path: string) => {
				const entries = testState.dirs.get(path)
				if (!entries) throw new Error(`Missing dir: ${path}`)
				return entries
			}),
			readFile: vi.fn(async (path: string) => {
				const content = testState.files.get(path)
				if (content === undefined) throw new Error(`Missing file: ${path}`)
				return content
			}),
		},
	},
}))

vi.mock("@pitaya/platform", () => ({
	getPlatform: () => testState.platform,
}))

const pluginsDir = "/vault/.pitaya/plugins"

type ReloadGlobals = typeof globalThis & { reloadEvents?: string[] }

function createHost(): PluginHost {
	return createPluginHost({
		getVaultPath: () => null,
		community: {
			isAllowed: () => true,
			getBlockedReason: (pluginId: string) => testState.blocked.get(pluginId) ?? null,
			styles: {
				install: (pluginId: string, css: string | null) => testState.styles.set(pluginId, css),
				remove: (pluginId: string) => testState.styles.delete(pluginId),
			},
		},
	} as unknown as PluginHostServices)
}

function definitionSource(pluginId: string, body = "") {
	return [
		'const { definePlugin } = require("@pitaya.md/api")',
		"module.exports = definePlugin({",
		`	manifest: { id: "${pluginId}", name: "${pluginId}", version: "0.1.0", requires: "0.1.0", author: "Tester", description: "Test", icon: "puzzle" },`,
		body,
		"})",
	].join("\n")
}

function recordEvent(event: string) {
	return `globalThis.reloadEvents = [...(globalThis.reloadEvents ?? []), "${event}"]`
}

function registerPluginFiles(pluginId: string, main: string, styles?: string) {
	const pluginDir = `${pluginsDir}/${pluginId}`
	testState.dirs.set(pluginsDir, [{ path: pluginDir, name: pluginId, isDir: true }])
	testState.files.set(
		`${pluginDir}/pitaya.json`,
		JSON.stringify({
			id: pluginId,
			version: "0.1.0",
			main: "main.js",
			...(styles && { styles: "styles.css" }),
		}),
	)
	testState.files.set(`${pluginDir}/main.js`, main)
	if (styles) testState.files.set(`${pluginDir}/styles.css`, styles)
}

let host: PluginHost

beforeEach(() => {
	resetPluginStore()
	testState.files.clear()
	testState.dirs.clear()
	testState.styles.clear()
	testState.blocked.clear()
	delete (globalThis as ReloadGlobals).reloadEvents
	host = createHost()
})

describe("community plugins", () => {
	it("loads CommonJS community bundles", async () => {
		registerPluginFiles("common-js-plugin", definitionSource("common-js-plugin"))

		await host.discoverCommunityPlugins(pluginsDir)

		expect(usePluginStore.getState().plugins["common-js-plugin"]?.community).toBe(true)
		expect(host.getCommunityPluginLoadError("common-js-plugin")).toBeNull()
	})

	it("loads self-contained ESM community bundles", async () => {
		registerPluginFiles(
			"esm-plugin",
			'export default { manifest: { id: "esm-plugin", name: "ESM", version: "0.1.0", requires: "0.1.0", author: "Tester", description: "Test", icon: "puzzle" } }',
		)

		await host.discoverCommunityPlugins(pluginsDir)

		expect(usePluginStore.getState().plugins["esm-plugin"]).toBeDefined()
		expect(host.getCommunityPluginLoadError("esm-plugin")).toBeNull()
	})

	it("refuses a bundle that requires another module", async () => {
		registerPluginFiles(
			"editor-plugin",
			`require("@codemirror/state")\n${definitionSource("editor-plugin")}`,
		)

		await host.discoverCommunityPlugins(pluginsDir)

		expect(host.getCommunityPluginLoadError("editor-plugin")).toContain(
			'Cannot require "@codemirror/state"',
		)
	})

	it("stores the loader error when a bundle does not export a plugin definition", async () => {
		registerPluginFiles("bad-plugin", "export const value = 1;")

		await host.discoverCommunityPlugins(pluginsDir)

		expect(usePluginStore.getState().plugins["bad-plugin"]).toBeUndefined()
		expect(host.getCommunityPluginLoadError("bad-plugin")).toContain(
			"Plugin bundle must export a definePlugin(...) object as default",
		)
	})

	it("stores the loader error when a plugin declares an unknown permission", async () => {
		registerPluginFiles(
			"unknown-permission-plugin",
			definitionSource("unknown-permission-plugin").replace(
				'icon: "puzzle" }',
				'icon: "puzzle", permissions: ["notifications", "native:everything"] }',
			),
		)

		await host.discoverCommunityPlugins(pluginsDir)

		expect(usePluginStore.getState().plugins["unknown-permission-plugin"]).toBeUndefined()
		expect(host.getCommunityPluginLoadError("unknown-permission-plugin")).toContain(
			'Unknown plugin permission "native:everything"',
		)
	})

	it("rejects bundled plugins with unknown permissions", () => {
		const definition = definePlugin({
			manifest: {
				id: "bad-bundled-plugin",
				name: "Bad Bundled Plugin",
				version: "0.1.0",
				requires: "0.1.0",
				author: "Tester",
				description: "Test plugin",
				icon: "puzzle",
				permissions: ["native:everything" as never],
			},
		})

		expect(() => host.registerBundledPlugins([definition])).toThrow(
			'Unknown plugin permission "native:everything"',
		)
	})

	it("reloads enabled community plugins from the latest bundle", async () => {
		registerPluginFiles(
			"reload-plugin",
			definitionSource(
				"reload-plugin",
				`activation: "startup", activate: () => { ${recordEvent("load-v1")}; return () => { ${recordEvent("unload-v1")} } },`,
			),
		)
		await host.discoverCommunityPlugins(pluginsDir)
		await host.enablePlugin("reload-plugin")

		testState.files.set(
			`${pluginsDir}/reload-plugin/main.js`,
			definitionSource(
				"reload-plugin",
				`activation: "startup", activate: () => { ${recordEvent("load-v2")} },`,
			),
		)
		await host.reloadCommunityPlugins(pluginsDir)

		expect((globalThis as ReloadGlobals).reloadEvents).toEqual(["load-v1", "unload-v1", "load-v2"])
		expect(usePluginStore.getState().plugins["reload-plugin"].status).toBe("enabled")
	})

	it("never runs the code of a blocked plugin, and stops one that runs", async () => {
		registerPluginFiles(
			"bad",
			`${recordEvent("evaluated")}\n${definitionSource("bad", `activation: "startup", activate: () => () => { ${recordEvent("stopped")} },`)}`,
		)
		testState.blocked.set("bad", "It reads secrets.")
		await host.discoverCommunityPlugins(pluginsDir)

		expect((globalThis as ReloadGlobals).reloadEvents).toBeUndefined()
		expect(host.getCommunityPluginLoadError("bad")).toBe("It reads secrets.")

		testState.blocked.clear()
		await host.discoverCommunityPlugins(pluginsDir)
		await host.enablePlugin("bad")
		testState.blocked.set("bad", "It reads secrets.")
		await host.syncBlockedPlugins()

		expect((globalThis as ReloadGlobals).reloadEvents).toEqual(["evaluated", "stopped"])
		expect(usePluginStore.getState().plugins.bad).toBeUndefined()
		expect(host.getCommunityPluginLoadError("bad")).toBe("It reads secrets.")
	})

	it("does not enable discovered community plugins during reload", async () => {
		registerPluginFiles(
			"disabled-plugin",
			definitionSource(
				"disabled-plugin",
				`activation: "startup", activate: () => { ${recordEvent("loaded")} },`,
			),
		)

		await host.discoverCommunityPlugins(pluginsDir)
		await host.reloadCommunityPlugins(pluginsDir)

		expect((globalThis as ReloadGlobals).reloadEvents).toBeUndefined()
		expect(usePluginStore.getState().plugins["disabled-plugin"].status).toBe("loaded")
	})

	it("scopes plugin styles to markdown surfaces for the enabled lifecycle", async () => {
		registerPluginFiles(
			"styled-plugin",
			definitionSource("styled-plugin", "contributes: { markdown: {} },"),
			".custom-callout { color: red }",
		)

		await host.discoverCommunityPlugins(pluginsDir)
		await host.enablePlugin("styled-plugin")

		expect(testState.styles.get("styled-plugin")).toContain(
			":where(.markdown-surface) .custom-callout",
		)

		await host.disableAllPlugins()

		expect(testState.styles.has("styled-plugin")).toBe(false)
	})

	it("rejects plugin styles without markdown contributions", async () => {
		registerPluginFiles(
			"unscoped-plugin",
			definitionSource("unscoped-plugin"),
			".custom-callout { color: red }",
		)

		await host.discoverCommunityPlugins(pluginsDir)

		expect(usePluginStore.getState().plugins["unscoped-plugin"]).toBeUndefined()
		expect(host.getCommunityPluginLoadError("unscoped-plugin")).toContain(
			"A stylesheet requires markdown contributions",
		)
	})

	it("replaces plugin styles during hot reload", async () => {
		registerPluginFiles(
			"style-reload-plugin",
			definitionSource("style-reload-plugin", "contributes: { markdown: {} },"),
			".custom-callout { color: red }",
		)

		await host.discoverCommunityPlugins(pluginsDir)
		await host.enablePlugin("style-reload-plugin")
		testState.files.set(
			`${pluginsDir}/style-reload-plugin/styles.css`,
			".custom-callout { color: blue }",
		)

		await host.reloadCommunityPlugins(pluginsDir)

		expect(testState.styles.get("style-reload-plugin")).toContain("blue")
	})
})
