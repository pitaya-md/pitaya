import { defineEventHandlers, EventTarget } from "../dom/events"
import type { PlatformInfo } from "../host"
import { reportMissing } from "../missing"

export interface MediaState {
	darkMode: boolean
	viewport: PlatformInfo["viewport"]
	touch: boolean
}

function evaluateMedia(query: string, state: MediaState): boolean {
	return query.split(",").some((alternative) =>
		alternative.split(/\band\b/).every((part) => {
			const condition = part.trim().replace(/^\(|\)$/g, "")
			if (condition === "all" || condition === "screen" || condition === "only screen") return true
			const [feature = "", value = ""] = condition.split(":").map((piece) => piece.trim())
			switch (feature) {
				case "prefers-color-scheme":
					return value === (state.darkMode ? "dark" : "light")
				case "prefers-reduced-motion":
					return value === "no-preference"
				case "hover":
				case "any-hover":
					return value === (state.touch ? "none" : "hover")
				case "pointer":
				case "any-pointer":
					return value === (state.touch ? "coarse" : "fine")
				case "min-width":
					return state.viewport.width >= Number.parseFloat(value)
				case "max-width":
					return state.viewport.width <= Number.parseFloat(value)
				case "min-height":
					return state.viewport.height >= Number.parseFloat(value)
				case "max-height":
					return state.viewport.height <= Number.parseFloat(value)
				case "orientation":
					return (
						value === (state.viewport.width >= state.viewport.height ? "landscape" : "portrait")
					)
				default:
					reportMissing(`matchMedia("(${condition})")`)
					return false
			}
		}),
	)
}

export class MediaQueryList extends EventTarget {
	constructor(
		readonly media: string,
		readonly $state: MediaState,
	) {
		super()
	}

	get matches(): boolean {
		return evaluateMedia(this.media, this.$state)
	}

	addListener(callback: () => void): void {
		this.addEventListener("change", callback)
	}

	removeListener(callback: () => void): void {
		this.removeEventListener("change", callback)
	}
}
defineEventHandlers(MediaQueryList.prototype, ["change"])
