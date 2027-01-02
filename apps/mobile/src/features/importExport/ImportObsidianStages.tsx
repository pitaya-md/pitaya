import { router, Stack } from "expo-router"
import { useEffect } from "react"

import { FormRow, FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import { FormChoiceRow, FormProgress, FormTextField } from "@/features/importExport/FormFields"
import { HeaderActions, useCloseSheetStack } from "@/features/importExport/HeaderActions"
import { useImport } from "@/features/importExport/ImportContext"
import { pushImportStep, replaceImportStep } from "@/features/importExport/importNavigation"
import { formatCount, obsidianTitle } from "@/features/importExport/importPlan"
import type { DetectChoice } from "@/features/importExport/importTypes"
import { goToStart } from "@/features/navigation/routes"

const COMPATIBILITY =
	"Notes, attachments, properties, templates, daily notes and bookmarks come over. Themes and plugins come only on a computer. Dataview, Templater and Canvas don’t. Your notes in the Obsidian vault never change."

const PRIMARY_LABELS: Record<DetectChoice, string> = {
	files: "Next",
	obs: "Import",
	open: "Open",
}

export function ImportObsidianScreen() {
	const { actions, derived, state } = useImport()
	const folder = state.folder
	if (!folder) return null
	const choice = state.detectChoice

	function proceed() {
		if (choice === "files") {
			actions.takeFolderFiles()
			pushImportStep("review")
			return
		}
		void actions.runObsidian()
		pushImportStep("progress")
	}

	return (
		<>
			<Stack.Screen options={{ title: folder.name }} />
			<HeaderActions
				right={{
					disabled:
						state.busy ||
						(choice === "files" && folder.files.length === 0) ||
						(choice === "obs" && !state.destinationFolder.trim()),
					label: PRIMARY_LABELS[choice],
					onPress: proceed,
					primary: true,
				}}
			/>
			<NativeForm>
				<FormSection title="Obsidian vault">
					<FormRow title="Notes" value={formatCount(folder.notes)} />
					<FormRow title="Attachments" value={formatCount(folder.attachments)} />
					<FormRow title="Templates" value={formatCount(folder.templates)} />
					<FormRow title="Bookmarks" value={formatCount(folder.bookmarks)} />
					<FormRow
						disabled={state.busy}
						onPress={() => void actions.changeFolder()}
						tint
						title="Choose another folder"
					/>
				</FormSection>
				<FormSection title="Import as">
					<FormChoiceRow
						onPress={() => actions.setDetectChoice("obs")}
						selected={choice === "obs"}
						subtitle="Notes and attachments are copied"
						title={`Copy into ${derived.vaultName}`}
					/>
					<FormChoiceRow
						onPress={() => actions.setDetectChoice("open")}
						selected={choice === "open"}
						subtitle="Notes stay where they are"
						title="Open as its own vault"
					/>
					<FormChoiceRow
						onPress={() => actions.setDetectChoice("files")}
						selected={choice === "files"}
						subtitle={`${formatCount(folder.files.length)} files`}
						title="Only its CSV, HTML and PDF files"
					/>
				</FormSection>
				{choice === "obs" ? (
					<FormSection footer={COMPATIBILITY} title="Destination">
						<FormTextField
							initialValue={state.destinationFolder}
							key={folder.path}
							label="Folder"
							onChangeText={actions.setDestinationFolder}
							placeholder="New folder"
						/>
						<FormToggle
							onValueChange={actions.setUsesSettings}
							subtitle="Attachment folder and daily note format"
							title="Use Obsidian settings"
							value={state.usesSettings}
						/>
					</FormSection>
				) : (
					<FormSection footer={COMPATIBILITY}>{null}</FormSection>
				)}
			</NativeForm>
		</>
	)
}

export function ImportProgressScreen() {
	const { actions, state } = useImport()
	const folder = state.folder
	const completed = state.copied
	const total = folder ? folder.notes + folder.attachments : 0
	const phase = folder && completed > folder.notes ? "attachments" : "notes"
	const label =
		state.obsidianMode === "open"
			? "Opening the vault…"
			: completed === 0
				? "Reading the vault…"
				: `${formatCount(completed)} of ${formatCount(total)} files · ${phase}`

	useEffect(() => {
		if (state.run === "done") replaceImportStep("obsidian-done")
		else if (state.run === "stopped" && router.canGoBack()) router.back()
	}, [state.run])

	return (
		<>
			<Stack.Screen options={{ title: state.obsidianMode === "open" ? "Opening" : "Importing" }} />
			{state.obsidianMode === "copy" ? (
				<HeaderActions left={{ label: "Cancel", onPress: actions.cancelRun }} />
			) : null}
			<NativeForm>
				<FormSection footer={state.obsidianMode === "copy" ? "If you cancel, the notes that came until then stay in your vault." : undefined} title={folder?.name}>
					<FormProgress label={label} value={total > 0 ? Math.min(completed / total, 1) : 0} />
				</FormSection>
			</NativeForm>
		</>
	)
}

function attachmentLabel(attachments: string): string {
	if (attachments === "note") return "Beside the note"
	return attachments === "/" ? "Vault root" : attachments.slice(1)
}

export function ImportObsidianDoneScreen() {
	const { state } = useImport()
	const close = useCloseSheetStack()
	const folder = state.folder
	const outcome = state.outcome
	const finish = () => {
		close()
		goToStart()
	}
	if (!folder || !outcome) return null
	const isCopy = state.obsidianMode === "copy"
	const { applied } = outcome
	const footer = isCopy
		? `Saved to ${state.destinationFolder.trim()}.`
		: "Its Obsidian settings now apply. Nothing in the folder was rewritten."

	return (
		<>
			<Stack.Screen options={{ title: obsidianTitle(state.obsidianMode) }} />
			<HeaderActions right={{ label: "Done", onPress: finish, primary: true }} />
			<NativeForm>
				{isCopy ? (
					<FormSection footer={footer} title={`${folder.name} imported`}>
						<FormRow title="Notes" value={formatCount(outcome.notes)} />
						<FormRow title="Attachments" value={formatCount(outcome.attachments)} />
					</FormSection>
				) : (
					<FormSection footer={footer} title={`${folder.name} is open`}>
						{null}
					</FormSection>
				)}
				<FormSection title="Settings">
					{applied.attachments ? (
						<FormRow title="Attachment location" value={attachmentLabel(applied.attachments)} />
					) : null}
					{applied.dailyNotes ? <FormRow title="Daily notes" value={applied.dailyNotes} /> : null}
					<FormRow title="Templates" value={formatCount(applied.templates)} />
					<FormRow title="Bookmarks" value={formatCount(applied.bookmarks)} />
					<FormRow title="Properties" value={formatCount(applied.properties)} />
				</FormSection>
				{outcome.findings.length > 0 ? (
					<FormSection title="Not supported in Pitaya">
						{outcome.findings.map((finding) => (
							<FormRow
								key={finding.text}
								subtitle={finding.examples || undefined}
								title={finding.text}
								value={formatCount(finding.count)}
							/>
						))}
					</FormSection>
				) : null}
				{outcome.leftOut.length > 0 ? (
					<FormSection title="Left out">
						{outcome.leftOut.map(({ path, reason }) => (
							<FormRow key={path} subtitle={reason} title={path} />
						))}
					</FormSection>
				) : null}
			</NativeForm>
		</>
	)
}
