import type { HostClient } from "./client"
import type { PlatformInfo } from "./host"
import { missingApi, missingValue } from "./missing"
import { createNodeModules } from "./node/modules"
import { createObsidianModule } from "./obsidian/module"
import { createPitayaModule } from "./pitaya/module"

type ModuleFactory = () => unknown

/** Shipped as they are. They only run code here, never against a real browser layout. */
const editorModules: Record<string, ModuleFactory> = {
	"@codemirror/autocomplete": () => require("@codemirror/autocomplete"),
	"@codemirror/commands": () => require("@codemirror/commands"),
	"@codemirror/language": () => require("@codemirror/language"),
	"@codemirror/lint": () => require("@codemirror/lint"),
	"@codemirror/search": () => require("@codemirror/search"),
	"@codemirror/state": () => require("@codemirror/state"),
	"@codemirror/view": () => require("@codemirror/view"),
	"@lezer/common": () => require("@lezer/common"),
	"@lezer/highlight": () => require("@lezer/highlight"),
	"@lezer/lr": () => require("@lezer/lr"),
}

const unavailable = ["@electron/remote", "@codemirror/collab"]

export function createRequire(client: HostClient, platform: PlatformInfo) {
	const pitaya = () => createPitayaModule()
	const factories: Record<string, ModuleFactory> = {
		obsidian: () => createObsidianModule(client, platform),
		"@pitaya.md/api": pitaya,
		"@cortex.md/api": pitaya,
		moment: () => require("moment"),
		...editorModules,
	}
	for (const name of unavailable) factories[name] = () => missingValue(`require("${name}")`)
	if (platform.formFactor === "desktop") {
		Object.assign(factories, createNodeModules(client, platform))
	}
	const loaded = new Map<string, unknown>()
	return (id: string): unknown => {
		const name = id.startsWith("node:") ? id.slice(5) : id
		if (loaded.has(name)) return loaded.get(name)
		const factory = factories[name]
		if (!factory) throw missingApi(`require("${id}")`)
		const module = factory()
		loaded.set(name, module)
		return module
	}
}
