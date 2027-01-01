import { CLOUD_SERVER_LABEL, DEFAULT_CLOUD_SYNC_SERVER_URL } from "@pitaya/core"
import { router, Stack } from "expo-router"
import { useState } from "react"
import { Alert } from "react-native"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { type AccountState, DELETED_ACCOUNT, signIn, useAccount } from "@/features/account/account"
import {
	chooseServer,
	getAccountServer,
	isCloudServer,
	serverLabel,
} from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"
import { toast } from "@/features/feedback/useToast"
import { FormHeader, FormPicker } from "@/features/onboarding/FormControls"
import { FormTextField } from "@/features/sync/FormControls"

type ServerKind = "cloud" | "self-hosted"

const serverOptions: { label: string; value: ServerKind }[] = [
	{ label: CLOUD_SERVER_LABEL, value: "cloud" },
	{ label: "Self-hosted", value: "self-hosted" },
]

function closeRoute(): void {
	if (router.canGoBack()) router.back()
}

export function SignInScreen() {
	return <SignInForm onDone={closeRoute} />
}

function accountFooter({ deletedAccount, isAvailable, removedFrom }: AccountState): string {
	if (!isAvailable) return "Expo Go can't sign in. Install the Pitaya app."
	const page = "The page of the server opens for you to sign in. Pitaya never sees your password."
	if (deletedAccount) return `${DELETED_ACCOUNT} ${page}`
	return removedFrom ? `This device was removed from ${removedFrom}. ${page}` : page
}

export function SignInForm({ onCancel, onDone }: { onCancel?: () => void; onDone: () => void }) {
	const state = useAccount()
	const { isAvailable, server } = state
	const [kind, setKind] = useState<ServerKind>(isCloudServer(server) ? "cloud" : "self-hosted")
	const [address, setAddress] = useState(isCloudServer(server) ? "" : server)
	const [busy, setBusy] = useState(false)

	async function open(page: "signIn" | "register") {
		if (busy) return
		setBusy(true)
		try {
			await chooseServer(kind === "cloud" ? DEFAULT_CLOUD_SYNC_SERVER_URL : address)
			const account = await signIn(page)
			if (!account) return
			toast(`Signed in to ${serverLabel(getAccountServer())}`)
			onDone()
		} catch (error) {
			Alert.alert("Couldn't sign in", describeProblem(error))
		} finally {
			setBusy(false)
		}
	}

	return (
		<>
			{onCancel ? null : <Stack.Screen options={{ title: "Sign in" }} />}
			<NativeForm>
				{onCancel ? (
					<FormSection>
						<FormHeader title="Sign in" />
					</FormSection>
				) : null}
				<FormSection
					footer={
						kind === "self-hosted"
							? "The address of your Pitaya Sync server. On your home network, use the computer's IP and port."
							: undefined
					}
					title="Server"
				>
					<FormPicker
						icon={{ name: "server", sf: "server.rack" }}
						label="Server"
						onChange={setKind}
						options={serverOptions}
						value={kind}
					/>
					{kind === "self-hosted" ? (
						<FormTextField
							initialValue={address}
							keyboard="url"
							monospace
							onChangeText={setAddress}
							placeholder="http://192.168.0.10:8080"
						/>
					) : null}
				</FormSection>
				<FormSection footer={accountFooter(state)}>
					<FormRow
						disabled={busy || !isAvailable}
						onPress={() => void open("signIn")}
						tint
						title={busy ? "Signing in…" : "Sign in"}
					/>
					<FormRow
						disabled={busy || !isAvailable}
						onPress={() => void open("register")}
						title="Create account"
					/>
					{onCancel ? <FormRow disabled={busy} onPress={onCancel} title="Cancel" /> : null}
				</FormSection>
			</NativeForm>
		</>
	)
}
