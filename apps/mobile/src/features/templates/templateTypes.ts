import type { DatabasePreset } from "@/platform/databases"

export interface TeamTemplateMeta {
	ownerName: string
	groupName: string
	updatedLabel: string
}

export interface DatabasePreviewRow {
	name: string
	status: string
}

export interface DatabaseTemplate {
	id: string
	name: string
	defaultName: string
	defaultFolder: string
	meta: TeamTemplateMeta | null
	preset: DatabasePreset
	previewRows: DatabasePreviewRow[]
}
