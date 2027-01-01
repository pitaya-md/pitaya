import type { TemplateShareAudience } from "@pitaya/platform"

export type ShareAudience = TemplateShareAudience

export interface ShareGroup {
	id: string | null
	name: string
	memberCount: number
}

export interface ShareSubject {
	description: string
	viewNames: string[]
	propertyCount: number
	rowTemplateNames: string[]
	sampleCount: number
}

export interface ShareTemplateInput {
	folderPath: string | null
	audience: ShareAudience
	groupId: string | null
	name: string
	description: string
	includeRowTemplates: boolean
	includeSamples: boolean
}

export interface ShareTemplateOutcome {
	audience: ShareAudience
	groupName: string | null
	link: string | null
	name: string
}
