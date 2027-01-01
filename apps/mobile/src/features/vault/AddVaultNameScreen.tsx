import { useEffect } from "react"

import { useAccount } from "@/features/account/account"
import { StepField, StepNote, StepScreen, StepToggle } from "@/components/ui/StepScreen"
import { openFinishedVault } from "@/features/onboarding/finishStart"
import {
	asksSyncChoice,
	stepAfterQuestions,
	syncChoiceLabel,
} from "@/features/onboarding/flowRules"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"

const FIRST_NAME = "My Notes"

export function AddVaultNameScreen() {
	const flow = useAddVault()
	const { isFirst, patch, state } = flow
	const signedIn = useAccount().account !== null
	const showSync = asksSyncChoice(isFirst, signedIn)
	const wantsSync = state.mode === "sync" || (state.mode === null && signedIn)
	const name = state.name.trim() || FIRST_NAME
	const canCreate = name.length > 0

	useEffect(() => {
		if (!state.name) patch({ name: FIRST_NAME, mode: signedIn ? "sync" : "keep" })
		else if (state.mode === null) patch({ mode: signedIn ? "sync" : "keep" })
	}, [patch, signedIn, state.mode, state.name])

	async function create() {
		if (!canCreate) return
		const mode = showSync && wantsSync ? "sync" : "keep"
		patch({ mode, name, path: state.path ?? "create" })
		const next = stepAfterQuestions({
			isFirst,
			signedIn,
			usesObsidianSettings: false,
			wantsSync: mode === "sync",
		})
		if (next === "scheme" || next === "protection") {
			pushAddVaultStep(next)
			return
		}
		await openFinishedVault({ ...flow, state: { ...state, mode, name } }, { signedIn })
	}

	return (
		<StepScreen
			message="It is a normal folder. You can change its name later."
			primary={{
				busy: state.busy,
				disabled: !canCreate,
				label: "Create Vault",
				onPress: () => void create(),
			}}
			symbol={{ name: "folder-plus", sf: "folder.badge.plus" }}
			title="Create your vault"
		>
			<StepField
				autoFocus={state.path !== "open"}
				defaultValue={state.name || FIRST_NAME}
				onChangeText={(next) => patch({ name: next })}
				onSubmit={() => void create()}
				placeholder="Vault name"
			/>
			{showSync ? (
				<StepToggle
					label={syncChoiceLabel(signedIn)}
					onValueChange={(on) => patch({ mode: on ? "sync" : "keep" })}
					value={wantsSync}
				/>
			) : null}
			{showSync ? (
				<StepNote>{`Otherwise the notes are only on this ${DEVICE_LABEL}. You can turn on sync at any time.`}</StepNote>
			) : (
				<StepNote>{`It stays only on this ${DEVICE_LABEL}. You can turn on sync later.`}</StepNote>
			)}
		</StepScreen>
	)
}
