export type TemplateShareKind = "note" | "database"

export type TemplateShareAudience = "team" | "link" | "market"

export interface TemplateBundleFile {
	path: string
	content: string
}

export interface TemplateBundle {
	format: 1
	kind: TemplateShareKind
	files: TemplateBundleFile[]
}

export interface TemplateShareInfo {
	id: string
	kind: TemplateShareKind
	audience: TemplateShareAudience
	groupId: string | null
	groupName: string | null
	ownerName: string
	name: string
	description: string
	version: number
	link: string | null
	updatedAt: string
}

export interface PublicTemplateInfo {
	slug: string
	kind: TemplateShareKind
	name: string
	description: string
	ownerName: string
	version: number
	fileCount: number
	updatedAt: string
}

export interface TemplateShareInput {
	kind: TemplateShareKind
	audience: TemplateShareAudience
	groupId: string | null
	name: string
	description: string
	includeSamples: boolean
	bundle: TemplateBundle
}

export interface TemplateShares {
	/** The templates for the team that this account can use. */
	listTeam(vaultId: string): Promise<TemplateShareInfo[]>
	fetch(vaultId: string, templateId: string): Promise<TemplateBundle>
	share(vaultId: string, input: TemplateShareInput): Promise<TemplateShareInfo>
	/** Replaces all but the kind. */
	update(vaultId: string, templateId: string, input: TemplateShareInput): Promise<TemplateShareInfo>
	/** The newest templates that everyone can use. */
	listMarket(): Promise<PublicTemplateInfo[]>
	open(slug: string): Promise<{ template: PublicTemplateInfo; bundle: TemplateBundle }>
}
