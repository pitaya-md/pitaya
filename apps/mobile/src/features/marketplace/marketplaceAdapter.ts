import { getErrorMessage, reportAppError, useVaultStore } from "@pitaya/core"
import { useSettingsStore } from "@pitaya/settings"
import { useEffect, useMemo, useSyncExternalStore } from "react"

import { toast } from "@/features/feedback/useToast"
import type { MarketplaceTemplate } from "@/features/marketplace/marketplaceTypes"
import { presentSheet } from "@/features/navigation/routes"
import { fetchPublicTemplate } from "@/features/templates/publicTemplates"
import { addOpenedTemplate } from "@/features/templates/templatesAdapter"
import { useLoadedTemplates } from "@/features/templates/templatesStore"
import { listPublicTemplates, type PublicTemplate } from "@/platform/templates"

export type TemplateKindFilter = "all" | "note" | "database"

interface MarketplaceExtras {
	addedTemplateIds: ReadonlySet<string>
	templates: MarketplaceTemplate[]
}

const listeners = new Set<() => void>()
let templates: MarketplaceTemplate[] = []
let loading: Promise<void> | null = null

function show(next: MarketplaceTemplate[]): void {
	templates = next
	for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function listTemplates(): MarketplaceTemplate[] {
	return templates
}

function formatUpdated(updatedAt: string): string {
	const date = new Date(updatedAt)
	if (Number.isNaN(date.getTime())) return ""
	return date.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })
}

function toMarketplaceTemplate(info: PublicTemplate): MarketplaceTemplate {
	return {
		id: info.slug,
		name: info.name,
		author: info.ownerName,
		isDatabase: info.kind === "database",
		group: "market",
		version: String(info.version),
		updated: formatUpdated(info.updatedAt),
		source: "Pitaya marketplace",
		includes: `${info.fileCount} ${info.fileCount === 1 ? "file" : "files"}`,
		lead: info.description,
		files: [],
		preview: [],
	}
}

function loadMarketTemplates(): Promise<void> {
	loading ??= listPublicTemplates()
		.then((listed) => show(listed.map(toMarketplaceTemplate)))
		.catch(() => {
			loading = null
		})
	return loading
}

export function useMarketplaceExtras(): MarketplaceExtras {
	const shown = useSyncExternalStore(subscribe, listTemplates, listTemplates)
	const own = useLoadedTemplates().templates
	useEffect(() => {
		void loadMarketTemplates()
	}, [])
	return useMemo(
		() => ({
			addedTemplateIds: new Set(own.flatMap(({ remote }) => remote?.id ?? [])),
			templates: shown,
		}),
		[own, shown],
	)
}

export function applyCommunityTheme(familyName: string): void {
	void useSettingsStore
		.getState()
		.updateSetting("appearance", "theme", familyName)
		.catch((cause: unknown) =>
			reportAppError({
				operation: "update-setting",
				source: "mobile-marketplace",
				cause,
				userMessage: "Unable to change the theme.",
			}),
		)
}


export function findTemplate(id: string | null): MarketplaceTemplate | null {
	return templates.find((template) => template.id === id) ?? null
}

export function isTemplateInVault(
	extras: MarketplaceExtras,
	template: MarketplaceTemplate,
): boolean {
	return template.group === "vault" || extras.addedTemplateIds.has(template.id)
}

export function matchesTemplateKind(
	template: MarketplaceTemplate,
	filter: TemplateKindFilter,
): boolean {
	if (filter === "all") return true
	return filter === "database" ? template.isDatabase : !template.isDatabase
}

export function templateMeta(template: MarketplaceTemplate): string {
	const author = template.author.split(" · ")[0] ?? template.author
	return `${author} · ${template.isDatabase ? "Database" : "Note"}`
}

export function openTemplate(template: MarketplaceTemplate): void {
	void fetchPublicTemplate(template.id)
		.then(() => presentSheet("from-template", { templateId: template.id }))
		.catch((error: unknown) => toast(getErrorMessage(error)))
}

export function addTemplate(template: MarketplaceTemplate): void {
	if (template.isDatabase) {
		openTemplate(template)
		return
	}
	const vault = useVaultStore.getState().vault
	if (!vault) {
		toast("Open a vault first")
		return
	}
	void fetchPublicTemplate(template.id)
		.then(() => addOpenedTemplate(vault.path, template.id))
		.then(() => {
			toast(`Added ${template.name} to Templates`)
		})
		.catch((error: unknown) => toast(getErrorMessage(error)))
}
