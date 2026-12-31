export const pitayaAppUrl = "pitaya://"

export type MarketplaceDeepLinkKind = "plugins" | "themes"

// Flip once the desktop app registers pitaya://marketplace/<kind>/<id>.
export const marketplaceDeepLinksSupported = false

export function getMarketplaceInstallUrl(kind: MarketplaceDeepLinkKind, id: string) {
	return `pitaya://marketplace/${kind}/${encodeURIComponent(id)}`
}

export function getInviteDeepLink(token: string) {
	return `pitaya://invite/${encodeURIComponent(token)}`
}
