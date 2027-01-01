import type { ReactNode } from "react"

import { NativeForm } from "@/components/ui/Form"
import { useAccount, whySignedOut } from "@/features/account/account"
import { SignInSection } from "@/features/account/SignInSection"

const WHY_AN_ACCOUNT =
	"Sync, sharing and members need a Pitaya account. Your vaults keep working offline without one."

export function useSignedIn(): boolean {
	return useAccount().account !== null
}

export function RequireAccount({ children }: { children: ReactNode }) {
	const state = useAccount()
	if (state.account) return children
	const reason = whySignedOut(state)
	return (
		<NativeForm>
			<SignInSection footer={reason ? `${reason} ${WHY_AN_ACCOUNT}` : WHY_AN_ACCOUNT} />
		</NativeForm>
	)
}
