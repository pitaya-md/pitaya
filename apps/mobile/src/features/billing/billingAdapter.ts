import { useEffect, useSyncExternalStore } from "react"

import { getAccountState, useAccount } from "@/features/account/account"
import { DRAGON_PLAN } from "@/features/billing/billingPlan"
import { askCore } from "@/platform/core"
import type { AccountPlan } from "../../../modules/pitaya-core"

const LABELS: Record<AccountPlan, string | undefined> = {
	dragon: DRAGON_PLAN.name,
	free: "Free",
	unknown: undefined,
}

const listeners = new Set<() => void>()
/** Nothing for a server without plans. */
const plans = new Map<string, AccountPlan | null>()

function subscribe(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

function keyOf(server: string, userId: string): string {
	return `${server}\n${userId}`
}

export async function refreshPlan(): Promise<AccountPlan | null> {
	const { account, server } = getAccountState()
	if (!account) return null
	const plan = await askCore((core) => core.plan(server))
	plans.set(keyOf(server, account.userId), plan)
	for (const listener of listeners) listener()
	return plan
}

/** The name of the plan. Nothing for one that this version does not know, or before the server told. */
export function usePlanLabel(): string | undefined {
	const { account, server } = useAccount()
	const key = account ? keyOf(server, account.userId) : null
	const plan = useSyncExternalStore(subscribe, () => (key ? plans.get(key) : undefined))
	useEffect(() => {
		if (!key) return
		refreshPlan().catch((error) => console.warn("[Plan unavailable]", error))
	}, [key])
	return plan ? LABELS[plan] : undefined
}
