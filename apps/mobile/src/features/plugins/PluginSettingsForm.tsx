import { useEffect, useState } from "react"

import { FormSection, FormToggle } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import {
	type PluginSettingField,
	resolvePluginSettingFields,
} from "@/features/plugins/settingFields"
import {
	SettingsPicker,
	SettingsSlider,
	SettingsTextField,
} from "@/features/settings/SettingsControls"
import { readPluginSettings, setPluginSetting } from "@/platform/plugins"
import { getErrorMessage } from "@/utils/reportAppError"

import type { PluginSettings } from "../../../modules/pitaya-core"

function reportFailure(error: unknown): void {
	console.error("[Plugin settings]", error)
	toast(getErrorMessage(error))
}

function toNumberSetting(text: string): number | null {
	const value = Number(text)
	return text.trim() !== "" && Number.isFinite(value) ? value : null
}

function PluginSettingRow({
	field,
	onChange,
}: {
	field: PluginSettingField
	onChange: (value: unknown) => void
}) {
	switch (field.type) {
		case "boolean":
			return (
				<FormToggle
					onValueChange={onChange}
					subtitle={field.description}
					title={field.label}
					value={field.value}
				/>
			)
		case "select":
			return (
				<SettingsPicker
					onChange={(value) => onChange(String(value))}
					options={field.options}
					title={field.label}
					value={field.value}
				/>
			)
		case "slider":
			return (
				<SettingsSlider
					max={field.max ?? 100}
					min={field.min ?? 0}
					onChange={onChange}
					step={field.step ?? 1}
					title={field.label}
					value={field.value}
					valueLabel={String(field.value)}
				/>
			)
		case "number":
			return (
				<SettingsTextField
					defaultValue={String(field.value)}
					key={field.value}
					numeric
					onCommit={(text) => {
						const value = toNumberSetting(text)
						if (value !== null && value !== field.value) onChange(value)
					}}
					subtitle={field.description}
					title={field.label}
				/>
			)
		default:
			return (
				<SettingsTextField
					defaultValue={field.value}
					key={field.value}
					onCommit={(text) => {
						if (text !== field.value) onChange(text)
					}}
					placeholder={
						field.placeholder ?? (field.type === "folder-path" ? "Enter path..." : undefined)
					}
					subtitle={field.description}
					title={field.label}
				/>
			)
	}
}

export function PluginSettingsForm({ plugin }: { plugin: string }) {
	const [settings, setSettings] = useState<PluginSettings>(null)

	useEffect(() => {
		let isCurrent = true
		readPluginSettings(plugin)
			.then((read) => {
				if (isCurrent) setSettings(read)
			})
			.catch(reportFailure)
		return () => {
			isCurrent = false
		}
	}, [plugin])

	async function change(key: string, value: unknown): Promise<void> {
		if (!settings) return
		setSettings({ ...settings, values: { ...settings.values, [key]: value } })
		await setPluginSetting(plugin, key, value).catch(reportFailure)
		setSettings(await readPluginSettings(plugin))
	}

	if (!settings) return null
	return (
		<FormSection>
			{resolvePluginSettingFields(settings.schema, settings.values).map((field) => (
				<PluginSettingRow
					field={field}
					key={field.key}
					onChange={(value) => void change(field.key, value).catch(reportFailure)}
				/>
			))}
		</FormSection>
	)
}
