import { type Href, router, Stack, useLocalSearchParams } from "expo-router"
import { useEffect, useState } from "react"

import { FormSection, NativeForm } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import { FormTextField } from "@/features/importExport/FormFields"
import { HeaderActions } from "@/features/importExport/HeaderActions"
import { useHideTabBar } from "@/features/navigation/tabBarVisibility"
import { useVaultTemplates } from "@/features/templates/templatesAdapter"
import { refreshTemplates } from "@/features/templates/templatesStore"
import {
	placeTemplate,
	readTemplatePlace,
	type Template,
	type TemplatePlace,
} from "@/platform/templates"
import { getErrorMessage } from "@/utils/reportAppError"

const SAMPLE_NOTE_TITLE = "Design review"

function routeHref(pathname: string, params: Record<string, string>): Href {
	return { params, pathname } as Href
}

export function openTemplateSettings(templateId: string): void {
	router.push(routeHref("/template-settings", { templateId }))
}

async function saveSettings(
	vaultPath: string,
	templateId: string,
	place: TemplatePlace,
): Promise<boolean> {
	try {
		await placeTemplate(vaultPath, templateId, place)
		await refreshTemplates()
		return true
	} catch (error) {
		toast(getErrorMessage(error))
		return false
	}
}

/** Where a note would go with what the person is writing. */
function useExamplePlace(
	vaultPath: string | null,
	template: Template | null,
	targetFolderPattern: string,
	fileNamePattern: string,
): TemplatePlace | null {
	const [place, setPlace] = useState<TemplatePlace | null>(null)

	useEffect(() => {
		if (!vaultPath || !template) return
		let canceled = false
		const written = { ...template, fileNamePattern, targetFolderPattern }
		readTemplatePlace(vaultPath, written, SAMPLE_NOTE_TITLE).then(
			(next) => {
				if (!canceled) setPlace(next)
			},
			(error: unknown) => toast(getErrorMessage(error)),
		)
		return () => {
			canceled = true
		}
	}, [fileNamePattern, targetFolderPattern, template, vaultPath])

	return place
}

export function TemplateSettingsScreen() {
	useHideTabBar()
	const params = useLocalSearchParams<{ templateId?: string | string[] }>()
	const templateId = Array.isArray(params.templateId) ? params.templateId[0] : params.templateId
	const { templates, vault } = useVaultTemplates()
	const template = templates.find((item) => item.id === templateId) ?? null
	const [folder, setFolder] = useState<string | null>(null)
	const [pattern, setPattern] = useState<string | null>(null)
	const [saving, setSaving] = useState(false)

	const currentFolder = folder ?? template?.targetFolderPattern ?? ""
	const currentPattern = pattern ?? template?.fileNamePattern ?? ""
	const place = useExamplePlace(vault?.path ?? null, template, currentFolder, currentPattern)

	if (!template || !vault) return <Stack.Screen options={{ title: "New notes" }} />

	const example = place
		? `Creates ${[place.folder, `${place.file || SAMPLE_NOTE_TITLE}.md`].filter(Boolean).join(" / ")}`
		: undefined

	function save() {
		if (saving || !template || !vault) return
		setSaving(true)
		void saveSettings(vault.path, template.id, {
			file: currentPattern,
			folder: currentFolder,
		}).then((saved) => {
			setSaving(false)
			if (saved && router.canGoBack()) router.back()
		})
	}

	return (
		<>
			<Stack.Screen options={{ title: "New notes" }} />
			<HeaderActions right={{ disabled: saving, label: "Save", onPress: save, primary: true }} />
			<NativeForm>
				<FormSection footer={example} title={template.name}>
					<FormTextField
						initialValue={template.targetFolderPattern}
						label="Folder"
						onChangeText={setFolder}
						placeholder={vault.name}
					/>
					<FormTextField
						initialValue={template.fileNamePattern}
						label="File name"
						monospace
						onChangeText={setPattern}
					/>
				</FormSection>
			</NativeForm>
		</>
	)
}
