import { useEffect, useEffectEvent, useState } from "react"

import {
	StepChoice,
	StepNote,
	StepScreen,
	StepSpinner,
	StepToggle,
} from "@/components/ui/StepScreen"
import { useAccount } from "@/features/account/account"
import {
	folderCountLabel,
	itemDetail,
	readFolderContents,
} from "@/features/onboarding/folderContents"
import { openFinishedVault, usesObsidianSettings } from "@/features/onboarding/finishStart"
import {
	asksSyncChoice,
	folderQuestion,
	stepAfterQuestions,
	syncChoiceLabel,
} from "@/features/onboarding/flowRules"
import { saveFolderExclusions } from "@/features/onboarding/unwired"
import { useAddVault } from "@/features/vault/addVaultContext"
import { pushAddVaultStep } from "@/features/vault/addVaultNavigation"
import { DEVICE_LABEL } from "@/features/vault/useVaultListItems"
import { openRegisteredVault } from "@/features/vault/vaultAccess"
import { showVaultError } from "@/features/vault/vaultErrors"
import { useVaultStore } from "@pitaya/core"

export function FolderScreen() {
	const flow = useAddVault()
	const { patch, setContents, setUsesObsidian, state } = flow
	const signedIn = useAccount().account !== null
	const [problem, setProblem] = useState<string | null>(null)
	const folder = state.folder
	const showSync = asksSyncChoice(flow.isFirst, signedIn)
	const wantsSync = state.mode === "sync"

	const openExistingVault = useEffectEvent(() =>
		openFinishedVault(
			{ ...flow, isFirst: false, state: { ...state, mode: "keep" } },
			{ signedIn },
		),
	)

	useEffect(() => {
		if (!folder) return
		let canceled = false
		void readFolderContents(folder.path).then(
			(contents) => {
				if (canceled) return
				if (contents.isVault) {
					const entry = useVaultStore.getState().resolveFolderOpen(folder.path)
					void (entry ? openRegisteredVault(entry) : openExistingVault()).catch((error: unknown) =>
						showVaultError("Couldn't open the vault", error),
					)
					return
				}
				setContents(contents)
				setUsesObsidian(contents.isObsidian)
				patch({
					mode: signedIn ? "sync" : "keep",
					name: folder.name || state.name,
					usesObsidian: contents.isObsidian,
				})
			},
			(error: unknown) => {
				if (!canceled) {
					setProblem("The folder could not be read.")
					showVaultError("Couldn't read the folder", error)
				}
			},
		)
		return () => {
			canceled = true
		}
	}, [folder, patch, setContents, setUsesObsidian, signedIn, state.name])

	if (!folder) {
		return (
			<StepScreen symbol={{ name: "folder", sf: "folder" }} title="Open a folder">
				<StepNote>Choose a folder first.</StepNote>
			</StepScreen>
		)
	}

	const contents = flow.contents
	if (!contents) {
		return (
			<StepScreen
				message="Looking into the folder."
				symbol={{ name: "folder", sf: "folder" }}
				title={folder.name || "Folder"}
			>
				<StepSpinner label="Looking into the folder" />
				{problem ? <StepNote>{problem}</StepNote> : null}
			</StepScreen>
		)
	}

	const question = folderQuestion(folder.name || "this folder", contents.isEmpty)
	const hidden = new Set(flow.hidden)
	const exclusion = saveFolderExclusions([])

	function toggle(name: string) {
		const next = new Set(flow.hidden)
		if (next.has(name)) next.delete(name)
		else next.add(name)
		flow.setHidden([...next])
	}

	async function continueOn() {
		const mode = showSync && wantsSync ? "sync" : "keep"
		patch({ mode })
		const next = stepAfterQuestions({
			isFirst: flow.isFirst,
			signedIn,
			usesObsidianSettings: usesObsidianSettings(flow),
			wantsSync: mode === "sync",
		})
		if (next === "scheme" || next === "protection") {
			pushAddVaultStep(next)
			return
		}
		await openFinishedVault({ ...flow, state: { ...flow.state, mode } }, { signedIn })
	}

	return (
		<StepScreen
			message={question.message}
			primary={{ busy: state.busy, label: "Continue", onPress: () => void continueOn() }}
			symbol={{ name: "folder-open", sf: "folder" }}
			title={question.title}
		>
			{contents.items.length > 0 ? (
				<StepNote>{folderCountLabel(contents, hidden)}</StepNote>
			) : null}
			{contents.items.map((item) => (
				<StepChoice
					detail={itemDetail(item)}
					key={item.name}
					onPress={() => toggle(item.name)}
					selected={!hidden.has(item.name)}
					symbol={{
						name: item.isFolder ? "folder" : "file",
						sf: item.isFolder ? "folder" : "doc",
					}}
					title={item.name}
				/>
			))}
			{contents.items.length > 0 && exclusion.status === "unsupported" ? (
				<StepNote>
					Choosing what shows is not on this phone yet. Everything in the folder shows.
				</StepNote>
			) : null}
			{contents.isObsidian ? (
				<StepToggle
					label="Import Obsidian vault"
					onValueChange={flow.setUsesObsidian}
					value={flow.usesObsidian}
				/>
			) : null}
			{contents.isObsidian ? (
				<StepNote>
					Brings its look, templates, bookmarks and types of properties. The files of Obsidian do
					not change.
				</StepNote>
			) : null}
			{showSync ? (
				<StepToggle
					label={syncChoiceLabel(signedIn)}
					onValueChange={(on) => patch({ mode: on ? "sync" : "keep" })}
					value={wantsSync}
				/>
			) : null}
			{showSync ? (
				<StepNote>{`Otherwise the notes are only on this ${DEVICE_LABEL}. You can turn on sync at any time.`}</StepNote>
			) : null}
		</StepScreen>
	)
}
