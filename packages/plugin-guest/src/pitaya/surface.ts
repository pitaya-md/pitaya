import type { ModalOpenOptions, PluginDefinition, PluginManifest } from "@pitaya.md/api"
import type { HostMessage, OpenTarget } from "../host"
import type { ViewHost } from "./shown-view"

export type StatusItem = NonNullable<
	NonNullable<PluginDefinition["contributes"]>["statusBarItems"]
>[number]

export interface Views {
	/** Tells the host about the views. No code of the plugin runs before one is on the screen. */
	add(): void
	/** Shows a view, and returns the id of its pane or dialog, where the guest has one. */
	open(id: string, target?: OpenTarget): string
	openModal(id: string, options?: ModalOpenOptions): string | null
	closeModal(instance: string): void
	receive(message: HostMessage): void
	close(): void
}

export interface StatusItems {
	follow(settings: Record<string, unknown>): void
	close(): void
}

/** How what a plugin contributes reaches the screen of the device. */
export interface Surface {
	/** What the host learns about the contributions, besides what every device needs. */
	describe(definition: PluginDefinition): Record<string, unknown>
	createViews(host: ViewHost): Views
	createStatusItems(
		definition: PluginDefinition,
		items: readonly StatusItem[],
		settings: Record<string, unknown>,
		run: (command: string) => void,
	): StatusItems
	getVaultPath(manifest: PluginManifest): string | null
}
