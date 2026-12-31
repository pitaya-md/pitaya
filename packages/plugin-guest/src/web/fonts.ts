import { DOMException } from "../dom/exception"
import { reportMissing } from "../missing"

/** Knows what a plugin says of a font. The app draws with the fonts of the system alone. */
export class FontFace {
	status = "unloaded"
	display = "auto"
	style = "normal"
	weight = "normal"
	stretch = "normal"
	unicodeRange = "U+0-10FFFF"
	/** Never settles, because no font arrives. */
	readonly loaded = new Promise<never>(() => {})

	constructor(
		public family: string,
		_source: unknown,
		descriptors: Record<string, string> = {},
	) {
		Object.assign(this, descriptors)
	}

	load(): Promise<never> {
		reportMissing("FontFace.load (fonts of plugins do not show)")
		this.status = "error"
		return Promise.reject(new DOMException("The font cannot be loaded", "NetworkError"))
	}
}

export class FontFaceSet extends Set<FontFace> {
	readonly status = "loaded"
	readonly ready = Promise.resolve(this)

	check(): boolean {
		return false
	}

	async load(): Promise<FontFace[]> {
		return []
	}

	addEventListener(): void {}

	removeEventListener(): void {}
}
