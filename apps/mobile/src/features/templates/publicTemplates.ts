import { type DatabasePreset, readDatabasePreset } from "@/platform/databases"
import {
	openPublicTemplate,
	type PublicTemplate,
	readSharedPreset,
	readTeamTemplate,
	type TemplateSource,
} from "@/platform/templates"

/** A template that everyone can use. It is a note or a database. */
export interface OpenedTemplate {
	template: PublicTemplate
	/** What the server gave, to add it to the vault. */
	content: string
	note: TemplateSource | null
	database: DatabasePreset | null
}

const opened = new Map<string, OpenedTemplate>()

/** Only one that was fetched already. */
export function getOpenedTemplate(slug: string): OpenedTemplate | null {
	return opened.get(slug) ?? null
}

export async function fetchPublicTemplate(slug: string): Promise<OpenedTemplate> {
	const known = opened.get(slug)
	if (known) return known
	const { content, template } = await openPublicTemplate(slug)
	const preset = readSharedPreset(content)
	const fetched: OpenedTemplate = {
		content,
		database: preset === null ? null : readDatabasePreset(preset),
		note: readTeamTemplate(content, { ...template, groupName: null, id: slug }),
		template,
	}
	opened.set(slug, fetched)
	return fetched
}
