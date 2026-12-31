import { missingApi, partialRecord, reportMissing } from "../missing"
import { Events } from "./component"
import type { MetadataCache } from "./metadata"

type PropertyType =
	| "aliases"
	| "checkbox"
	| "date"
	| "datetime"
	| "multitext"
	| "number"
	| "tags"
	| "text"

interface PropertyInfo {
	name: string
	type: PropertyType
	widget: PropertyType
	occurrences: number
}

const DATE = /^\d{4}-\d{2}-\d{2}$/
const DATE_TIME = /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/

function inferType(name: string, value: unknown): PropertyType {
	if (name === "tags" || name === "aliases") return name
	if (Array.isArray(value)) return "multitext"
	if (typeof value === "number") return "number"
	if (typeof value === "boolean") return "checkbox"
	if (typeof value === "string" && DATE.test(value)) return "date"
	if (typeof value === "string" && DATE_TIME.test(value)) return "datetime"
	return "text"
}

/**
 * Undocumented. The types come from the values in the vault's notes. The first value that is not
 * empty decides, because the host does not tell plugins which types the user chose.
 */
export class MetadataTypeManager extends Events {
	readonly registeredTypeWidgets = partialRecord("app.metadataTypeManager.registeredTypeWidgets")
	readonly #metadata: MetadataCache

	constructor(metadata: MetadataCache) {
		super()
		this.#metadata = metadata
	}

	get properties(): Record<string, PropertyInfo> {
		return this.getAllProperties()
	}

	/** By the name in lower case. */
	getAllProperties(): Record<string, PropertyInfo> {
		const found: Record<string, PropertyInfo> = {}
		const decided = new Set<string>()
		for (const path of this.#metadata.getCachedFiles()) {
			const properties = this.#metadata.getCache(path)?.frontmatter ?? {}
			for (const [name, value] of Object.entries(properties)) {
				const key = name.toLowerCase()
				found[key] ??= { name, type: "text", widget: "text", occurrences: 0 }
				const info = found[key]
				info.occurrences++
				if (decided.has(key) || value === null || value === "") continue
				decided.add(key)
				info.type = inferType(key, value)
				info.widget = info.type
			}
		}
		return found
	}

	getPropertyInfo(name: string): PropertyInfo | undefined {
		return this.getAllProperties()[name.toLowerCase()]
	}

	getAssignedType(_name: string): null {
		reportMissing("app.metadataTypeManager.getAssignedType (the types that the user chose)")
		return null
	}

	getAssignedWidget(_name: string): null {
		reportMissing("app.metadataTypeManager.getAssignedWidget (the types that the user chose)")
		return null
	}

	async setType(name: string, type: string): Promise<void> {
		throw missingApi(`app.metadataTypeManager.setType("${name}", "${type}")`)
	}
}
