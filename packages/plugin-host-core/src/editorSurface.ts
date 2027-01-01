import {
	registerCalloutType,
	registerMarkdownInline,
	registerMarkdownSemantic,
} from "@pitaya/renderer"
import type { Disposable, PluginDefinition } from "@pitaya.md/api"

type MarkdownContributions = NonNullable<NonNullable<PluginDefinition["contributes"]>["markdown"]>

export interface PluginSettingsAccess {
	get(key: string): unknown
	onChange(key: string, listener: (value: unknown) => void): Disposable
}

function toDisposable(dispose: () => void): Disposable {
	return { dispose }
}

export function registerMarkdownContributions(
	pluginId: string,
	markdown: Pick<MarkdownContributions, "inline" | "semantic" | "callouts">,
	settings: PluginSettingsAccess,
): Disposable[] {
	const disposables: Disposable[] = []
	for (const rule of markdown.inline ?? []) {
		const register = () => registerMarkdownInline(rule, pluginId)
		if (!rule.when) {
			disposables.push(toDisposable(register()))
			continue
		}
		const settingKey = rule.when
		let unregister: (() => void) | null = settings.get(settingKey) === true ? register() : null
		disposables.push(
			settings.onChange(settingKey, (value) => {
				unregister?.()
				unregister = value === true ? register() : null
			}),
			toDisposable(() => unregister?.()),
		)
	}
	for (const rule of markdown.semantic ?? []) {
		disposables.push(toDisposable(registerMarkdownSemantic(rule, pluginId)))
	}
	for (const callout of markdown.callouts ?? []) {
		disposables.push(toDisposable(registerCalloutType(callout, pluginId)))
	}
	return disposables
}
