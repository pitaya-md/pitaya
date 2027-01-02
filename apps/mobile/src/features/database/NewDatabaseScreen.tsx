import { router, Stack, useLocalSearchParams } from "expo-router"
import { type ReactNode, useEffect, useMemo, useState } from "react"

import { FormRow, FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import type { SymbolName } from "@/components/ui/Symbol"
import { convertFolder, createDatabase } from "@/features/database/databaseActions"
import { firstName, noteCountLabel } from "@/features/database/databaseFormat"
import { readParam } from "@/features/database/databaseNavigation"
import { toast } from "@/features/feedback/useToast"
import { FormChoiceRow, FormPicker, FormTextField } from "@/features/importExport/FormFields"
import { HeaderActions } from "@/features/importExport/HeaderActions"
import { openDatabase } from "@/features/navigation/routes"
import { useStackScreenOptions } from "@/features/navigation/useStackScreenOptions"
import { type TeamDatabase, useLoadedTemplates } from "@/features/templates/templatesStore"
import {
	type DatabasePreset,
	type PlainFolder,
	readDatabasePresets,
	readPlainFolders,
} from "@/platform/databases"
import { useVaultStore } from "@/stores/vaultStore"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getBaseName, toVaultRelativePath } from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"

const MAX_FOLDERS = 8
const UNTITLED = "Untitled database"
const PRESET_ICONS: Record<string, SymbolName> = {
	contacts: { name: "briefcase", sf: "briefcase" },
	empty: { name: "plus", sf: "plus" },
	meetings: { name: "users", sf: "person.2" },
	projects: { name: "table", sf: "tablecells" },
	reading: { name: "book-open", sf: "book" },
}
const TABLE_ICON: SymbolName = { name: "table", sf: "tablecells" }
const TEAM_ICON: SymbolName = { name: "kanban", sf: "rectangle.split.3x1" }

type Choice =
	| { kind: "preset"; preset: DatabasePreset; team?: TeamDatabase }
	| { kind: "folder"; folder: PlainFolder }

function choiceKey(choice: Choice | null): string {
	if (!choice) return "none"
	return choice.kind === "folder" ? `folder:${choice.folder.folderPath}` : `preset:${choice.preset.id}`
}

function propertyCountLabel(count: number): string {
	return `${count} ${count === 1 ? "property" : "properties"}`
}

function describeChoice(choice: Choice, title: string): string {
	if (choice.kind === "folder") {
		const { folderPath, notes, properties } = choice.folder
		return `${noteCountLabel(notes)} and ${propertyCountLabel(properties)} stay where they are. A view note, ${getBaseName(folderPath)}.md, holds the views.`
	}
	const { team } = choice
	if (team) {
		return `Each row is a note in ${title}/. This is your copy: if ${firstName(team.ownerName)} updates the template, this database stays as it is.`
	}
	return `Each row is a note in ${title}/.`
}

async function submitChoice(
	choice: Choice,
	parentPath: string,
	name: string,
	samples: boolean,
): Promise<string | null> {
	try {
		if (choice.kind === "folder") {
			await convertFolder(choice.folder.folderPath)
			return choice.folder.folderPath
		}
		return await createDatabase({
			hasSamples: samples,
			name,
			parentPath,
			preset: choice.preset.text,
		})
	} catch (error) {
		toast(getErrorMessage(error))
		return null
	}
}

function usePlainFolders(): PlainFolder[] {
	const vaultPath = useVaultStore((state) => state.vault?.path)
	const [folders, setFolders] = useState<PlainFolder[]>([])
	useEffect(() => {
		if (!vaultPath) return
		readPlainFolders(vaultPath, MAX_FOLDERS).then(setFolders, (error: unknown) =>
			console.warn("[databases] the folders were not read:", error),
		)
	}, [vaultPath])
	return folders
}

export function NewDatabaseScreen() {
	const params = useLocalSearchParams<{
		parentPath?: string | string[]
		start?: string | string[]
	}>()
	const stackOptions = useStackScreenOptions()
	const vault = useVaultStore((state) => state.vault)
	const files = useVaultStore((state) => state.files)
	const teamDatabases = useLoadedTemplates().teamDatabases
	const plainFolders = usePlainFolders()
	const [presets] = useState(readDatabasePresets)
	const [name, setName] = useState("")
	const [parentPath, setParentPath] = useState(
		() => readParam(params.parentPath) ?? vault?.path ?? "",
	)
	const [choice, setChoice] = useState<Choice | null>(null)
	const [samples, setSamples] = useState(true)
	const [busy, setBusy] = useState(false)
	const foldersFirst = readParam(params.start) === "folder"
	const presetName =
		choice?.kind === "preset" && choice.preset.id !== "empty" ? choice.preset.name : UNTITLED
	const title = name.trim() || presetName

	const locationOptions = useMemo(() => {
		if (!vault) return []
		const folders = files
			.filter(
				(file) => file.isDir && toVaultRelativePath(file.path, vault.path)?.split("/").length === 1,
			)
			.slice(0, 12)
		const options = [
			{ label: vault.name, value: vault.path },
			...folders.map((folder) => ({ label: getBaseName(folder.path), value: folder.path })),
		]
		if (parentPath && !options.some((option) => option.value === parentPath)) {
			options.push({
				label: toVaultRelativePath(parentPath, vault.path) ?? getBaseName(parentPath),
				value: parentPath,
			})
		}
		return options
	}, [files, parentPath, vault])

	function choosePreset(preset: DatabasePreset, team?: TeamDatabase) {
		triggerSelectionHaptic()
		setChoice({ kind: "preset", preset, team })
		if (!name.trim() && preset.id !== "empty") setName(preset.name)
	}

	function chooseFolder(folder: PlainFolder) {
		triggerSelectionHaptic()
		setChoice({ folder, kind: "folder" })
		setName(getBaseName(folder.folderPath))
	}

	async function finish() {
		if (!choice || busy || !parentPath) return
		setBusy(true)
		const folderPath = await submitChoice(choice, parentPath, title, samples)
		setBusy(false)
		if (!folderPath) return
		if (router.canGoBack()) router.back()
		openDatabase(folderPath)
	}

	function cancel() {
		if (router.canGoBack()) router.back()
	}

	const isSelectedPreset = (preset: DatabasePreset) =>
		choice?.kind === "preset" && choice.preset.id === preset.id

	const presetsSection = (
		<FormSection key="presets" title="Start with">
			{presets.map((preset) => (
				<FormChoiceRow
					icon={PRESET_ICONS[preset.id] ?? TABLE_ICON}
					key={preset.id}
					onPress={() => choosePreset(preset)}
					selected={isSelectedPreset(preset)}
					subtitle={preset.id === "empty" ? "No properties yet" : preset.hint}
					title={preset.name}
				/>
			))}
		</FormSection>
	)

	const teamSection =
		teamDatabases.length > 0 ? (
			<FormSection key="team" title={`From ${teamDatabases[0].groupName ?? "your team"}`}>
				{teamDatabases.map((shared) => (
					<FormChoiceRow
						icon={TEAM_ICON}
						key={shared.id}
						onPress={() => choosePreset(shared, shared)}
						selected={isSelectedPreset(shared)}
						subtitle={`Shared by ${firstName(shared.ownerName)}`}
						title={shared.name}
					/>
				))}
			</FormSection>
		) : null

	const foldersSection =
		plainFolders.length > 0 ? (
			<FormSection key="folders" title="Use notes you already have">
				{plainFolders.map((folder) => (
					<FormChoiceRow
						icon={{ name: "folder", sf: "folder" }}
						key={folder.folderPath}
						onPress={() => chooseFolder(folder)}
						selected={choice?.kind === "folder" && choice.folder.folderPath === folder.folderPath}
						subtitle={`${noteCountLabel(folder.notes)} · ${propertyCountLabel(folder.properties)}`}
						title={folder.label}
					/>
				))}
			</FormSection>
		) : null

	const startSections: ReactNode[] = foldersFirst
		? [foldersSection, presetsSection, teamSection]
		: [presetsSection, teamSection, foldersSection]

	return (
		<>
			<Stack.Screen
				options={{
					...stackOptions,
					headerLargeTitleEnabled: false,
					headerShown: true,
					title: "New database",
				}}
			/>
			<HeaderActions
				left={{ label: "Cancel", onPress: cancel }}
				right={{
					disabled: !choice || busy,
					label: "Create",
					onPress: () => void finish(),
					primary: true,
				}}
			/>
			<NativeForm>
				<FormSection footer={choice ? describeChoice(choice, title) : undefined}>
					{choice?.kind === "folder" ? (
						<FormRow
							icon={TABLE_ICON}
							title={choice.folder.label}
							value={noteCountLabel(choice.folder.notes)}
						/>
					) : (
						<FormTextField
							initialValue={name}
							key={choiceKey(choice)}
							label="Name"
							onChangeText={setName}
							placeholder={UNTITLED}
						/>
					)}
					{choice?.kind === "folder" ? null : (
						<FormPicker
							label="Location"
							onChange={setParentPath}
							options={locationOptions}
							value={parentPath}
						/>
					)}
					{choice?.kind === "preset" && choice.preset.sampleCount > 0 ? (
						<FormToggle onValueChange={setSamples} title="Sample notes" value={samples} />
					) : null}
				</FormSection>
				{startSections}
			</NativeForm>
		</>
	)
}
