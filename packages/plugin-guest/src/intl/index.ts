import type { CollatorOptions, InstallIntl, IntlHost } from "../host"
import { createCollatorClass } from "./collator"

type Part =
	| "getCanonicalLocales"
	| "Locale"
	| "PluralRules"
	| "NumberFormat"
	| "DateTimeFormat"
	| "ListFormat"
	| "RelativeTimeFormat"
	| "DisplayNames"
	| "Segmenter"

/**
 * Each package puts its class on `Intl` when it is evaluated, and looks there for the classes in
 * `needs`. Only English data is included.
 */
const parts: Record<Part, { needs: Part[]; load(): void }> = {
	getCanonicalLocales: {
		needs: [],
		load: () => require("@formatjs/intl-getcanonicallocales/polyfill-force.js"),
	},
	Locale: {
		needs: ["getCanonicalLocales"],
		load: () => require("@formatjs/intl-locale/polyfill-force.js"),
	},
	PluralRules: {
		needs: ["getCanonicalLocales", "Locale"],
		load() {
			require("@formatjs/intl-pluralrules/polyfill-force.js")
			require("@formatjs/intl-pluralrules/locale-data/en.js")
		},
	},
	NumberFormat: {
		needs: ["PluralRules"],
		load() {
			require("@formatjs/intl-numberformat/polyfill-force.js")
			require("@formatjs/intl-numberformat/locale-data/en.js")
		},
	},
	DateTimeFormat: {
		needs: ["NumberFormat"],
		load() {
			require("@formatjs/intl-datetimeformat/polyfill-force.js")
			require("@formatjs/intl-datetimeformat/locale-data/en.js")
			require("@formatjs/intl-datetimeformat/add-all-tz.js")
		},
	},
	ListFormat: {
		needs: ["getCanonicalLocales", "Locale"],
		load() {
			require("@formatjs/intl-listformat/polyfill-force.js")
			require("@formatjs/intl-listformat/locale-data/en.js")
		},
	},
	RelativeTimeFormat: {
		needs: ["NumberFormat"],
		load() {
			require("@formatjs/intl-relativetimeformat/polyfill-force.js")
			require("@formatjs/intl-relativetimeformat/locale-data/en.js")
		},
	},
	DisplayNames: {
		needs: ["getCanonicalLocales", "Locale"],
		load() {
			require("@formatjs/intl-displaynames/polyfill-force.js")
			require("@formatjs/intl-displaynames/locale-data/en.js")
		},
	},
	Segmenter: {
		needs: ["getCanonicalLocales", "Locale"],
		load: () => require("@formatjs/intl-segmenter/polyfill-force.js"),
	},
}

function defineMethod(target: object, name: string, value: unknown): void {
	Object.defineProperty(target, name, { value, configurable: true, writable: true })
}

/**
 * Puts `Intl` and the locale methods of the standard library on an engine that has none. Every part
 * loads when it is first used, because the time zones and locale data are large.
 */
const install: InstallIntl = (host: IntlHost, timeZone: string) => {
	const intl = {} as typeof Intl
	defineMethod(globalThis, "Intl", intl)
	const loaded = new Set<Part>()
	const use = (name: Part) => {
		if (loaded.has(name)) return
		loaded.add(name)
		const { needs, load } = parts[name]
		needs.forEach(use)
		Reflect.deleteProperty(intl, name)
		load()
		if (name === "DateTimeFormat") {
			const { DateTimeFormat } = intl as unknown as {
				DateTimeFormat: { __setDefaultTimeZone(zone: string): void }
			}
			DateTimeFormat.__setDefaultTimeZone(timeZone)
		}
	}
	for (const name of Object.keys(parts) as Part[]) {
		Object.defineProperty(intl, name, {
			configurable: true,
			get() {
				use(name)
				return Reflect.get(intl, name)
			},
		})
	}
	const Collator = createCollatorClass(host)
	defineMethod(intl, "Collator", Collator)

	const collators = new Map<string, Intl.Collator>()
	defineMethod(
		String.prototype,
		"localeCompare",
		function localeCompare(
			this: string,
			other: string,
			locales?: string | string[],
			options?: CollatorOptions,
		) {
			const key = locales || options ? JSON.stringify([locales, options]) : ""
			let collator = collators.get(key)
			if (!collator) {
				collator = new Collator(locales, options)
				collators.set(key, collator)
			}
			return collator.compare(`${this}`, `${other}`)
		},
	)

	const delegate = (prototype: object, name: string, format: "DateTimeFormat" | "NumberFormat") => {
		defineMethod(prototype, name, function (this: unknown, ...args: unknown[]) {
			use(format)
			return Reflect.apply(Reflect.get(prototype, name) as () => string, this, args)
		})
	}
	delegate(Number.prototype, "toLocaleString", "NumberFormat")
	delegate(BigInt.prototype, "toLocaleString", "NumberFormat")
	for (const name of ["toLocaleString", "toLocaleDateString", "toLocaleTimeString"]) {
		delegate(Date.prototype, name, "DateTimeFormat")
	}
	return intl
}

export default install
