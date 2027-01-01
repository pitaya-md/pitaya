import { getPlatform } from "@pitaya/platform"

import { openSettings } from "@/features/navigation/routes"
import type { MarketplaceKind } from "../../../modules/pitaya-core"

export function openMarketplace(): void {
	openSettings("marketplace")
}

export type MarketplaceEntryKind = MarketplaceKind | "template"

export function openMarketplaceEntry(entryId: string, kind: MarketplaceEntryKind = "plugin"): void {
	openSettings("marketplace-detail", { id: entryId, kind })
}

export function openMarketplaceReadme(entryId: string, kind: MarketplaceKind): void {
	openSettings("marketplace-readme", { id: entryId, kind })
}

export async function openExternalUrl(url: string): Promise<void> {
	await getPlatform().app.openExternalUrl(url)
}
