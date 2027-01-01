
import { FormSection } from "@/components/ui/Form"
import { PropertyPicker, PropertyTextField } from "@/features/properties/PropertyControls"
import type { Template } from "@/platform/templates"
import { updateSetting, useSettings } from "@/features/settings/useSettings"

const NO_TEMPLATE = ""

export function DailyNotesSection({ templates }: { templates: readonly Template[] }) {
	const settings = useSettings((settings) => settings.dailyNotes)

	return (
		<FormSection footer="Where and how daily notes are created." title="Daily notes">
			<PropertyTextField
				initialValue={settings.folder}
				key={`folder-${settings.folder}`}
				keyboard="url"
				label="Folder"
				onCommit={(value) => {
					const folder = value.trim()
					if (folder !== settings.folder) updateSetting("dailyNotes", "folder", folder)
				}}
				placeholder="Vault root"
			/>
			<PropertyTextField
				initialValue={settings.format}
				key={`format-${settings.format}`}
				keyboard="url"
				label="Date format"
				onCommit={(value) => {
					const format = value.trim()
					if (format && format !== settings.format) {
						updateSetting("dailyNotes", "format", format)
					}
				}}
				placeholder="yyyy-MM-dd"
			/>
			<PropertyPicker
				icon={{ name: "layout-template", sf: "doc.on.doc" }}
				onChange={(value) => updateSetting("dailyNotes", "templateId", value)}
				options={[
					{ label: "None", value: NO_TEMPLATE },
					...templates.map((template) => ({ label: template.name, value: template.id })),
				]}
				title="Template"
				value={settings.templateId}
			/>
		</FormSection>
	)
}
