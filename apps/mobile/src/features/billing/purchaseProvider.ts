import * as WebBrowser from "expo-web-browser"

import { refreshPlan } from "@/features/billing/billingAdapter"
import { BILLING_URL } from "@/sync/serverConfig"

export type PurchaseProviderId = "web-checkout" | "app-store" | "play-billing"

export type PurchaseResult = "purchased" | "pending" | "cancelled"

export interface PurchaseProvider {
	id: PurchaseProviderId
	isAvailable(): Promise<boolean>
	purchase(planId: string): Promise<PurchaseResult>
	restore(): Promise<void>
}

async function hasDragon(): Promise<boolean> {
	return (await refreshPlan()) === "dragon"
}

export const webCheckoutProvider: PurchaseProvider = {
	id: "web-checkout",
	isAvailable: async () => true,
	purchase: async () => {
		const result = await WebBrowser.openBrowserAsync(BILLING_URL)
		if (result.type === "cancel" || result.type === "dismiss") {
			return (await hasDragon()) ? "purchased" : "cancelled"
		}
		return (await hasDragon()) ? "purchased" : "pending"
	},
	restore: async () => {
		await hasDragon()
	},
}

export function selectPurchaseProvider(): PurchaseProvider {
	return webCheckoutProvider
}
