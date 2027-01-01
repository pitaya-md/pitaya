import type { PastedInvite } from "@/features/onboarding/inviteLink"

let pending: PastedInvite | null = null

export function rememberInvite(invite: PastedInvite): void {
	pending = invite
}

export function takeInvite(): PastedInvite | null {
	const invite = pending
	pending = null
	return invite
}
