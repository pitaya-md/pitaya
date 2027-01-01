import type { MarkdownSemanticSurface } from "@pitaya.md/api"
import type { HostClient } from "./client"
import { describeFailure } from "./failure"
import type { HostMessage } from "./host"
import type { SectionToRender } from "./obsidian/sections"
import type { PluginRunner } from "./runner"

/** What the host can call, by name. */
export type Lifecycle = Record<string, (args: Record<string, unknown>) => unknown>

export function loadBundle(client: HostClient, requireModule: (id: string) => unknown): unknown {
	const module: { exports: unknown } = { exports: {} }
	if (!client.host.loadPlugin) throw new Error("The host has no bundle for this plugin")
	client.host.loadPlugin()(module, module.exports, requireModule)
	return module.exports
}

/** The calls that go to the plugin as they are. */
export function createLifecycle(runner: PluginRunner): Lifecycle {
	return {
		enable: () => runner.enable(),
		disable: () => runner.disable(),
		openSettings: () => runner.openSettings(),
		closeSettings: () => runner.closeSettings(),
		openView: ({ viewType, state }) =>
			runner.openView(`${viewType}`, state as Record<string, unknown>),
		renderSection: ({ section }) => runner.renderSection(section as SectionToRender),
		releaseSection: ({ id }) => runner.releaseSection(id as number),
		suggest: ({ path }) => runner.suggest(`${path}`),
		chooseSuggestion: ({ index, from, to }) =>
			runner.chooseSuggestion(index as number, from as number, to as number),
		fileMenu: ({ path }) => runner.fileMenu(`${path}`),
		editorMenu: ({ path }) => runner.editorMenu(`${path}`),
		closeMenu: ({ id, chosen }) => runner.closeMenu(id as number, chosen as number | null),
		unavailableCommands: () => runner.unavailableCommands(),
		runCommand: ({ id, payload }) => runner.runCommand(`${id}`, payload),
		replaceTexts: ({ texts, surface }) =>
			runner.replaceTexts(texts as string[], surface as MarkdownSemanticSurface),
		findFolds: ({ path, text, fromLine }) =>
			runner.findFolds(`${path}`, `${text}`, fromLine as number),
		encodeProperty: ({ type, value }) => runner.encodeProperty(`${type}`, value),
		setSetting: ({ key, value }) => runner.setSetting(`${key}`, value),
	}
}

export async function answer(
	client: HostClient,
	lifecycle: Lifecycle,
	{ id, method, args }: HostMessage & { type: "call" },
): Promise<void> {
	try {
		const ok = (await lifecycle[method]?.(args)) ?? null
		client.emit({ type: "result", id, ok })
	} catch (error) {
		client.emit({ type: "result", id, error: describeFailure(error) })
	}
}
