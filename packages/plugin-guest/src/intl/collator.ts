import { callable } from "../callable"
import type { CollatorOptions, CompareText, IntlHost } from "../host"

const defaultOptions = {
	usage: "sort",
	sensitivity: "variant",
	ignorePunctuation: false,
	numeric: false,
	caseFirst: "false",
} as const

/** `Intl.Collator` over the comparison that the host provides. */
export function createCollatorClass(host: IntlHost) {
	return callable(
		class Collator {
			readonly #locale: string
			readonly #options: Required<CollatorOptions>
			#compare: CompareText | null = null

			constructor(locales?: string | string[], options: CollatorOptions = {}) {
				const [locale] = Intl.getCanonicalLocales(locales)
				const keywords = new Intl.Locale(locale ?? host.language)
				this.#locale = keywords.toString()
				this.#options = {
					usage: options.usage ?? defaultOptions.usage,
					sensitivity: options.sensitivity ?? defaultOptions.sensitivity,
					ignorePunctuation: options.ignorePunctuation ?? defaultOptions.ignorePunctuation,
					numeric: options.numeric ?? keywords.numeric ?? defaultOptions.numeric,
					caseFirst: options.caseFirst ?? keywords.caseFirst ?? defaultOptions.caseFirst,
				} as Required<CollatorOptions>
			}

			get compare(): CompareText {
				this.#compare ??= host.createCollator(this.#locale, JSON.stringify(this.#options))
				return this.#compare
			}

			resolvedOptions(): object {
				return { locale: this.#locale, collation: "default", ...this.#options }
			}

			static supportedLocalesOf(locales?: string | string[]): string[] {
				return Intl.getCanonicalLocales(locales)
			}
		},
	) as unknown as typeof Intl.Collator
}
