import type { HostClient } from "../client"
import { DOMParser } from "../dom/document"
import { missingApi, partialModule } from "../missing"
import type { HttpReply } from "../web/fetch"

type Listener = (event: object, ...details: unknown[]) => void

/**
 * Stands for a window that a plugin never shows, which plugins use to learn the title of a page. The
 * page is read and its scripts do not run.
 */
export function createHiddenWindow(client: HostClient, name: string): object {
	const listeners = new Map<string, Listener[]>()
	let title = ""

	const listen = (type: string, listener: Listener) => {
		listeners.set(type, [...(listeners.get(type) ?? []), listener])
	}
	const tell = (type: string, ...details: unknown[]) => {
		for (const listener of listeners.get(type) ?? []) listener({}, ...details)
	}
	const load = async (url: string) => {
		const { value, body } = await client.request<HttpReply>({
			type: "http",
			url,
			method: "GET",
			headers: {},
		})
		if (value.status >= 400) throw new Error(`Request failed, status ${value.status}`)
		const page = new DOMParser().parseFromString(new TextDecoder().decode(body), "text/html")
		title = page.querySelector("title")?.textContent?.trim() ?? ""
	}

	return partialModule(name, {
		webContents: partialModule(`${name}.webContents`, {
			on: listen,
			once: listen,
			getTitle: () => title,
			setAudioMuted: () => {},
		}),
		async loadURL(url: string): Promise<void> {
			try {
				await load(url)
			} catch (error) {
				tell("did-fail-load", -2, `${error}`, url)
				return
			}
			tell("did-finish-load")
		},
		destroy: () => listeners.clear(),
		close: () => listeners.clear(),
		show(): void {
			throw missingApi(`${name}.show`)
		},
	})
}
