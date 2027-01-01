export interface DragonPlan {
	name: string
	eyebrow: string
	headline: string
	body: string
	price: string
	period: string
	tagline: string
	cta: string
	selfHostingNote: string
	purchaseNote: string
}

export const DRAGON_PLAN: DragonPlan = {
	name: "Dragon",
	eyebrow: "Pitaya Sync",
	headline: "Sync when you want it. The files stay yours.",
	body: "Dragon gives Pitaya Sync more space, vaults and devices. Free syncs within its limits, for as long as you like, and the vault stays readable on disk.",
	price: "$2",
	period: "/ month",
	tagline: "More space, vaults and devices for the workspace you already own.",
	cta: "Upgrade to Dragon",
	selfHostingNote: "Self-hosting remains available. The plan is for Pitaya Cloud.",
	purchaseNote: "Checkout opens on pitaya.software and shows the price in your currency. Your plan updates here as soon as you come back.",
}
