import type { HostClient } from "../client"
import type { HTMLElement } from "../dom/element"
import { missingApi } from "../missing"
import { setIconSource } from "../obsidian/icons"
import { DocumentStatusItems } from "./status-items"
import type { Surface } from "./surface"
import { DocumentViews } from "./views"

/** A computer draws the plugin's document. */
export function createDocumentSurface(client: HostClient, body: HTMLElement): Surface {
	setIconSource(() => client.query({ type: "icons.names" }))
	return {
		describe: () => ({}),
		createViews: (host) => new DocumentViews(client, body, host),
		createStatusItems: ({ manifest }, items, settings, run) =>
			new DocumentStatusItems(client, manifest.id, items, settings, body, run),
		getVaultPath() {
			throw missingApi("ctx.vault.getVaultPath")
		},
	}
}
