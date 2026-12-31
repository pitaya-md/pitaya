import type { PluginDefinition } from "@pitaya.md/api"
import type { HostClient } from "../client"
import type { HTMLElement } from "../dom/element"
import { createHtml } from "../dom/extensions"
import { getIcon, setIcon, setTooltip } from "../obsidian/icons"
import { loneIcon } from "./view-nodes"

type StatusItem = NonNullable<
	NonNullable<PluginDefinition["contributes"]>["statusBarItems"]
>[number]

interface ShownItem {
	element: HTMLElement
	when: string | undefined
}

/** What a plugin declares for the status bar. An item with `when` follows that setting. */
export class StatusItems {
	readonly #pluginId: string
	readonly #container: HTMLElement
	readonly #run: (command: string) => void
	readonly #items: readonly ShownItem[]

	constructor(
		client: HostClient,
		pluginId: string,
		items: readonly StatusItem[],
		settings: Record<string, unknown>,
		body: HTMLElement,
		run: (command: string) => void,
	) {
		this.#pluginId = pluginId
		this.#run = run
		const app = createHtml("div", "app-container", undefined, body)
		this.#container = createHtml("div", "status-bar", undefined, app) as HTMLElement
		this.#items = items.map((item) => ({ element: this.#create(item), when: item.when }))
		this.follow(settings)
		items.forEach(({ position }, index) => {
			const node = this.#items[index].element.$id
			client.emit({ type: "status-bar-added", node, side: position })
		})
	}

	follow(settings: Record<string, unknown>): void {
		for (const { element, when } of this.#items) {
			element.style.display = !when || settings[when] === true ? "" : "none"
		}
	}

	close(): void {
		this.#container.parentElement?.remove()
	}

	#create({ text, icon, tooltip, command }: StatusItem): HTMLElement {
		const cls = `status-bar-item plugin-${this.#pluginId}`
		const element = createHtml("div", cls, undefined, this.#container) as HTMLElement
		if (icon && (getIcon(icon) || !text)) {
			setIcon(createHtml("span", "status-bar-item-icon", undefined, element), loneIcon(icon))
		}
		if (text) createHtml("span", "status-bar-item-segment", undefined, element).textContent = text
		if (tooltip) setTooltip(element, tooltip, { placement: "top" })
		if (command) {
			element.classList.add("mod-clickable")
			element.addEventListener("click", () => this.#run(command))
		}
		return element
	}
}
