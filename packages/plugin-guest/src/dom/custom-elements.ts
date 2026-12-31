import type { HTMLElement } from "./element"
import { reportListenerError } from "./events"
import { DOMException } from "./exception"

interface CustomElementReactions {
	connectedCallback?(): void
	disconnectedCallback?(): void
	attributeChangedCallback?(name: string, before: string | null, after: string | null): void
}

export type CustomElement = HTMLElement & CustomElementReactions
type CustomElementClass = (new () => CustomElement) & { observedAttributes?: string[] }

export interface CustomElementDefinition {
	readonly name: string
	readonly type: CustomElementClass
	readonly observed: ReadonlySet<string>
}

const validName = /^[a-z][^A-Z\s/>]*-[^A-Z\s/>]*$/

/** Elements that exist before their name is defined stay plain. Browsers would upgrade them. */
export class CustomElementRegistry {
	readonly $byName = new Map<string, CustomElementDefinition>()
	readonly #names = new Map<CustomElementClass, string>()
	readonly #waiting = new Map<string, ((type: CustomElementClass) => void)[]>()

	define(name: string, type: CustomElementClass): void {
		if (!validName.test(name)) {
			throw new DOMException(`"${name}" is not a valid custom element name`, "SyntaxError")
		}
		if (this.$byName.has(name) || this.#names.has(type)) {
			throw new DOMException(`"${name}" or its class is already defined`, "NotSupportedError")
		}
		const definition = { name, type, observed: new Set(type.observedAttributes) }
		this.$byName.set(name, definition)
		this.#names.set(type, name)
		Object.defineProperty(type.prototype, "$definition", { value: definition })
		for (const resolve of this.#waiting.get(name) ?? []) resolve(type)
		this.#waiting.delete(name)
	}

	get(name: string): CustomElementClass | undefined {
		return this.$byName.get(name)?.type
	}

	getName(type: CustomElementClass): string | null {
		return this.#names.get(type) ?? null
	}

	whenDefined(name: string): Promise<CustomElementClass> {
		const type = this.get(name)
		if (type) return Promise.resolve(type)
		return new Promise((resolve) => {
			this.#waiting.set(name, [...(this.#waiting.get(name) ?? []), resolve])
		})
	}
}

export const customElements = new CustomElementRegistry()

export function react(reaction: () => void): void {
	try {
		reaction()
	} catch (error) {
		reportListenerError(error)
	}
}
