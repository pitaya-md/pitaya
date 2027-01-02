import { type Href, router } from "expo-router"

import { toast, toastWithUndo } from "@/features/feedback/useToast"
import { getTeamTemplateMeta } from "@/features/templates/templatesAdapter"
import { getTemplateSource, refreshTemplates } from "@/features/templates/templatesStore"
import { mutateNote } from "@/notes/mutateNote"
import { fsApi } from "@/platform/fs"
import { insertTemplate, type Template } from "@/platform/templates"
import { assertVaultPathWritable } from "@/stores/accessStore"
import { useEditorStore } from "@/stores/editorStore"
import { getErrorMessage } from "@/utils/reportAppError"

export function presentInsertTemplate(filePath: string): void {
	router.push({ params: { filePath }, pathname: "/insert-template" } as Href)
}

function getNoteTitle(filePath: string): string {
	const name = filePath.split(/[\\/]/).pop() ?? filePath
	return name.replace(/\.md$/i, "")
}

export async function insertTemplateIntoNote(
	template: Template,
	filePath: string,
): Promise<boolean> {
	try {
		assertVaultPathWritable(filePath)
		const source = getTemplateSource(template)
		const offset = useEditorStore.getState().cursor?.offset ?? null
		let before = ""
		let after = ""
		await mutateNote(filePath, async (raw) => {
			before = raw
			after = await insertTemplate(filePath, raw, source, getNoteTitle(filePath), offset)
			return after
		})
		void refreshTemplates()
		const team = getTeamTemplateMeta(template)
		toastWithUndo(`Inserted “${template.name}”${team ? ` from ${team.groupName}` : ""}`, () => {
			mutateNote(filePath, (raw) =>
				fsApi.joinTypedText(after, raw, before),
			).catch((error: unknown) => toast(getErrorMessage(error)))
		})
		return true
	} catch (error) {
		toast(getErrorMessage(error))
		return false
	}
}
