import type { HostClient } from "../client"
import type { PlatformInfo } from "../host"
import { missingApi, partialModule, reportMissing } from "../missing"
import { createHiddenWindow } from "./hidden-window"

/** The parts of Electron that a host request can serve. The rest throws by name. */
export function createElectron(client: HostClient, platform: PlatformInfo, name: string): object {
	const shell = partialModule(`${name}.shell`, {
		openExternal: (url: string) => client.call({ type: "open-external", url: `${url}` }),
	})
	const clipboard = partialModule(`${name}.clipboard`, {
		writeText(text: string): void {
			void client.call({ type: "clipboard.write", text: `${text}` })
		},
	})
	const app = partialModule(`${name}.remote.app`, { getVersion: () => platform.obsidianVersion })
	const windowName = `${name}.remote.BrowserWindow`
	class PluginWindow {
		constructor(options?: { show?: boolean }) {
			if (options?.show !== false) throw missingApi(windowName)
			// biome-ignore lint/correctness/noConstructorReturn: the members report what they lack
			return createHiddenWindow(client, windowName)
		}

		static getFocusedWindow(): object {
			return partialModule(`${windowName}.getFocusedWindow()`, {
				show: () => reportMissing(`${windowName}.getFocusedWindow().show`),
			})
		}
	}
	const BrowserWindow = partialModule(windowName, PluginWindow)
	const ipcRenderer = partialModule(`${name}.ipcRenderer`, {
		/** Nobody answers here what plugins ask from the application of Obsidian. */
		sendSync: (channel: unknown) => reportMissing(`${name}.ipcRenderer.sendSync("${channel}")`),
	})
	return partialModule(name, {
		ipcRenderer,
		shell,
		clipboard,
		remote: partialModule(`${name}.remote`, { app, shell, clipboard, BrowserWindow }),
	})
}
