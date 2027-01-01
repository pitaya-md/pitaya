import type { InvitePreview } from "@pitaya/platform"
import { router, Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { describeProblem } from "@/features/account/problems"
import { useSignedIn } from "@/features/account/RequireAccount"
import { toast } from "@/features/feedback/useToast"
import { readParam } from "@/features/history/useVersionHistory"
import { openSettings, presentSheet } from "@/features/navigation/routes"
import { acceptInvite, previewInvite } from "@/features/vault/serverVaults"

function close(): void {
	if (router.canGoBack()) router.back()
	else router.replace("/")
}

export function InviteScreen() {
	const params = useLocalSearchParams<{ token?: string | string[]; linkKey?: string | string[] }>()
	const token = readParam(params.token)
	const linkKey = readParam(params.linkKey)
	const authenticated = useSignedIn()
	const [preview, setPreview] = useState<InvitePreview | null>(null)
	const [error, setError] = useState<string | null>(null)
	const [busy, setBusy] = useState(false)

	useEffect(() => {
		if (!token || !authenticated) return
		let canceled = false
		void previewInvite(token).then(
			(next) => {
				if (!canceled) setPreview(next)
			},
			(reason: unknown) => {
				if (!canceled) setError(describeProblem(reason))
			},
		)
		return () => {
			canceled = true
		}
	}, [authenticated, token])

	const join = async () => {
		if (!token || busy) return
		setBusy(true)
		try {
			const vault = await acceptInvite(token, linkKey)
			toast(`You joined ${vault.name}`)
			close()
			openSettings("sync/link")
		} catch (reason) {
			setError(describeProblem(reason))
		} finally {
			setBusy(false)
		}
	}

	const footer = !token
		? "This invite link is incomplete."
		: !authenticated
			? "Sign in on the server that this invite comes from to join."
			: (error ??
				(preview
					? `${preview.inviterName ?? "Someone"} invited you as ${preview.role}. After joining, link it to a folder on this device.`
					: "Checking the invite…"))

	return (
		<>
			<Stack.Screen
				options={{
					headerLargeTitleEnabled: false,
					title: preview ? `Join ${preview.vaultName}` : "Invite",
				}}
			/>
			<NativeForm>
				<FormSection footer={footer}>
					{authenticated ? (
						<FormRow
							disabled={!preview || busy}
							icon={{ name: "user-plus-corner", sf: "person.badge.plus" }}
							onPress={() => void join()}
							tint
							title={busy ? "Joining…" : "Join vault"}
						/>
					) : (
						<FormRow
							icon={{ name: "circle-user", sf: "person.crop.circle" }}
							onPress={() => presentSheet("sign-in")}
							tint
							title="Sign in or create account"
						/>
					)}
				</FormSection>
				<FormSection>
					<FormRow onPress={close} title="Not now" />
				</FormSection>
			</NativeForm>
		</>
	)
}
