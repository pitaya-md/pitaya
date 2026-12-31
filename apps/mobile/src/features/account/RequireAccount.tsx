import type { ReactNode } from "react"

import { NativeForm } from "@/components/ui/Form"
import { useAccount } from "@/features/account/account"
import { SignInSection } from "@/features/account/SignInSection"

export function useSignedIn(): boolean {
	return useAccount().account !== null
}

export function RequireAccount({ children }: { children: ReactNode }) {
	const signedIn = useSignedIn()
	if (signedIn) return children
	return (
		<NativeForm>
			<SignInSection footer="Sync, sharing and members need a Pitaya account. Your vaults keep working offline without one." />
		</NativeForm>
	)
}
