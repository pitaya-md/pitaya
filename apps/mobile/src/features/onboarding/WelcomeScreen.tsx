import { router } from "expo-router"
import { useEffect, useState } from "react"
import Animated, { FadeIn, useReducedMotion } from "react-native-reanimated"

import { StepChoice, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { useAccount } from "@/features/account/account"
import { stayInApp, useSharedItems } from "@/features/capture/sharedItems"
import { pickVaultFolder } from "@/features/vault/addVaultActions"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { openRegisteredVault } from "@/features/vault/vaultAccess"
import { showVaultError } from "@/features/vault/vaultErrors"
import type { VaultRegistryEntry } from "@/platform"
import { useVaultStore } from "@/stores/vaultStore"
import { triggerSelectionHaptic } from "@/utils/haptics"

export function WelcomeScreen({ startupError }: { startupError?: string | null }) {
	const recentVaults = useVaultStore((state) => state.recentVaults)
	const removeRecentVault = useVaultStore((state) => state.removeRecentVault)
	const waiting = useSharedItems((state) => state.items.length)
	useEffect(() => {
		if (waiting > 0) stayInApp()
	}, [waiting])
	const signedIn = useAccount().account !== null
	const flow = useAddVault()
	const still = useReducedMotion()
	const [busy, setBusy] = useState(false)
	const resume = recentVaults.length > 0

	async function openRecent(entry: VaultRegistryEntry) {
		triggerSelectionHaptic()
		setBusy(true)
		let failure: unknown
		try {
			await openRegisteredVault(entry)
		} catch (error) {
			failure = error
		}
		setBusy(false)
		if (failure !== undefined) {
			showVaultError(`Couldn't open “${entry.name}”`, failure)
			if (failure instanceof Error && /not found|missing/iu.test(failure.message)) {
				await removeRecentVault(entry.uuid)
			}
		}
	}

	async function openFolder() {
		triggerSelectionHaptic()
		flow.patch({ entry: null, mode: null, path: "open", remoteId: null })
		const result = await pickVaultFolder(flow.patch)
		if (result.kind === "picked") pushAddVaultStep("folder")
		if (result.kind === "existing") await openRecent(result.entry)
	}

	const body = (
		<StepScreen
			links={[
				{ label: "I have an invitation", onPress: () => router.push("/start/invitation") },
				{ label: "Use my own server", onPress: () => router.push("/start/server") },
			]}
			logo
			message={
				resume
					? "Open a vault, or add another one."
					: "Your notes live in folders called vaults. How do you want to start?"
			}
			title={resume ? "Pick up where you left off" : "Welcome to Pitaya"}
		>
			{startupError ? <StepNote>{startupError}</StepNote> : null}
			{waiting > 0 ? (
				<StepNote>
					{`What you shared is waiting (${waiting}). Open a vault to choose where it goes.`}
				</StepNote>
			) : null}
			{resume
				? recentVaults.slice(0, 8).map((entry) => (
						<StepChoice
							disabled={busy}
							key={entry.uuid}
							onPress={() => void openRecent(entry)}
							symbol={{ name: "folder", sf: "folder" }}
							title={entry.name}
						/>
					))
				: null}
			{resume ? null : (
				<>
					<StepChoice
						detail="Open a vault from there or start another one"
						disabled={busy}
						onPress={() => {
							triggerSelectionHaptic()
							router.push(signedIn ? "/start/vaults" : "/start/browser")
						}}
						symbol={{ name: "user", sf: "person" }}
						title="Sign in to my account"
					/>
					<StepChoice
						detail="Create a vault or open a folder on this phone"
						disabled={busy}
						onPress={() => {
							triggerSelectionHaptic()
							router.push("/start/local")
						}}
						symbol={{ name: "laptop", sf: "iphone" }}
						title="Use without an account"
					/>
				</>
			)}
			{resume ? (
				<>
					<StepChoice
						detail="Start from nothing, with the name that you want"
						disabled={busy}
						onPress={() => {
							flow.patch({
								entry: null,
								folder: null,
								mode: signedIn ? "sync" : "keep",
								name: "My Notes",
								path: "create",
								remoteId: null,
							})
							pushAddVaultStep("name")
						}}
						symbol={{ name: "plus", sf: "plus" }}
						title="Create a new vault"
					/>
					<StepChoice
						detail="For notes and documents that you already have"
						disabled={busy}
						onPress={() => void openFolder()}
						symbol={{ name: "folder-open", sf: "folder" }}
						title="Open a folder"
					/>
					<StepChoice
						detail="Download a vault you synced before"
						disabled={busy}
						onPress={() => router.push(signedIn ? "/start/vaults" : "/start/browser")}
						symbol={{ name: "download", sf: "icloud.and.arrow.down" }}
						title="Get a vault from my account"
					/>
				</>
			) : null}
		</StepScreen>
	)

	if (still) return body
	return <Animated.View entering={FadeIn.duration(280)} style={{ flex: 1 }}>{body}</Animated.View>
}
