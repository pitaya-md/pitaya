import { Stack } from "expo-router"
import { useEffect, useState } from "react"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import { FormText, FormTextField } from "@/features/importExport/FormFields"
import {
	CLOSE_ICON,
	HeaderActions,
	useCloseSheetStack,
} from "@/features/importExport/HeaderActions"
import { openDatabase, openNote } from "@/features/navigation/routes"
import {
	BLANK_TEMPLATE_FOLDER,
	type CreatedFromTemplate,
	createFromTemplateEntry,
	type CreateFromTemplateInput,
	type TemplateEntry,
	type TemplateVault,
} from "@/features/templates/templatesAdapter"
import { type NotePreview, previewTemplate } from "@/platform/templates"
import { getErrorMessage } from "@/utils/reportAppError"

const BODY_PREVIEW_LIMIT = 600

async function runCreate(
	vault: TemplateVault,
	entry: TemplateEntry,
	input: CreateFromTemplateInput,
): Promise<CreatedFromTemplate | null> {
	try {
		return await createFromTemplateEntry(vault, entry, input)
	} catch (error) {
		toast(getErrorMessage(error))
		return null
	}
}

/** A name that cannot be one keeps the last preview, and is refused when the note is made. */
function useNotePreview(
	vaultPath: string,
	entry: TemplateEntry,
	title: string,
): NotePreview | null {
	const [loaded, setLoaded] = useState<{ key: string; preview: NotePreview } | null>(null)

	useEffect(() => {
		if (entry.kind !== "note") return
		let canceled = false
		previewTemplate(vaultPath, entry.source, { folder: null, title }).then(
			(preview) => {
				if (!canceled) setLoaded({ key: entry.key, preview })
			},
			(error: unknown) => {
				if (!canceled && !title) toast(getErrorMessage(error))
			},
		)
		return () => {
			canceled = true
		}
	}, [entry, title, vaultPath])

	return loaded?.key === entry.key ? loaded.preview : null
}

function defaultTitle(entry: TemplateEntry, initialTitle: string): string {
	if (initialTitle) return initialTitle
	return entry.kind === "database" ? entry.database.defaultName : ""
}

function bodyExcerpt(body: string): string {
	const trimmed = body.trim()
	return trimmed.length > BODY_PREVIEW_LIMIT ? `${trimmed.slice(0, BODY_PREVIEW_LIMIT)}…` : trimmed
}

function teamFooter(entry: TemplateEntry): string | undefined {
	if (!entry.team) return undefined
	const updated = entry.team.updatedLabel ? ` · updated ${entry.team.updatedLabel}` : ""
	return `Shared by ${entry.team.ownerName} with ${entry.team.groupName}${updated}`
}

export function TemplatePreviewScreen({
	entry,
	initialTitle,
	standalone = false,
	vault,
}: {
	entry: TemplateEntry
	initialTitle: string
	standalone?: boolean
	vault: TemplateVault
}) {
	const close = useCloseSheetStack()
	const [title, setTitle] = useState(() => defaultTitle(entry, initialTitle))
	const [folderOverride, setFolderOverride] = useState<string | null>(null)
	const [creating, setCreating] = useState(false)

	const preview = useNotePreview(vault.path, entry, title.trim())
	const defaultFolder =
		entry.kind === "database"
			? entry.database.defaultFolder
			: entry.kind === "blank"
				? BLANK_TEMPLATE_FOLDER
				: (preview?.folder ?? "")
	const file =
		entry.kind === "note"
			? (preview?.file ?? "")
			: title.trim() || (entry.kind === "database" ? entry.database.defaultName : "Untitled")
	const folder = folderOverride ?? defaultFolder
	const fileLabel = entry.kind === "database" ? file : `${file}.md`
	const loading = entry.kind === "note" && !preview

	function create() {
		if (creating) return
		setCreating(true)
		void runCreate(vault, entry, {
			fileName: file,
			folder,
			title,
		}).then((created) => {
			if (!created) {
				setCreating(false)
				return
			}
			close()
			if (created.kind === "database") openDatabase(created.path)
			else openNote(created.path)
		})
	}

	return (
		<>
			<Stack.Screen options={{ title: entry.name }} />
			<HeaderActions
				left={standalone ? { icon: CLOSE_ICON, label: "Close", onPress: close } : undefined}
				right={{ disabled: creating || loading, label: "Create", onPress: create, primary: true }}
			/>
			<NativeForm>
				<FormSection>
					<FormTextField
						initialValue={title}
						label="Name"
						onChangeText={setTitle}
						placeholder={entry.kind === "database" ? "Database name" : "Untitled"}
					/>
				</FormSection>
				<FormSection footer={teamFooter(entry)} title="Location">
					<FormTextField
						initialValue={folder}
						key={loading ? "loading" : "ready"}
						label="Folder"
						onChangeText={setFolderOverride}
						placeholder={vault.name}
					/>
					<FormRow title="File" value={fileLabel} />
				</FormSection>
				{preview && preview.properties.length > 0 ? (
					<FormSection title="Properties">
						{preview.properties.map((property) => (
							<FormRow key={property.key} title={property.key} value={property.value || "Empty"} />
						))}
					</FormSection>
				) : null}
				{preview && preview.body.trim() ? (
					<FormSection title="Body">
						<FormText monospace text={bodyExcerpt(preview.body)} />
					</FormSection>
				) : null}
				{entry.kind === "database" ? (
					<FormSection
						footer="Creates a folder with the views and row templates. Rows start empty."
						title="Preview"
					>
						{entry.database.previewRows.map((row) => (
							<FormRow key={row.name} title={row.name} value={row.status} />
						))}
					</FormSection>
				) : null}
			</NativeForm>
		</>
	)
}
