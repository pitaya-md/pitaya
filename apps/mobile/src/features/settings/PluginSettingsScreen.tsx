import { Stack, useLocalSearchParams } from "expo-router"

import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { PluginSettingsForm } from "@/features/plugins/PluginSettingsForm"
import { hasPluginSettings, usePlugin } from "@/features/plugins/pluginsStore"

export function PluginSettingsScreen() {
	const { plugin: id } = useLocalSearchParams<{ plugin?: string }>()
	const plugin = usePlugin(id)

	return (
		<>
			<Stack.Screen options={{ title: plugin?.manifest.name ?? "Plugin" }} />
			<NativeForm>
				{plugin && hasPluginSettings(plugin) ? (
					<PluginSettingsForm plugin={plugin.manifest.id} />
				) : (
					<FormSection footer="Enable the plugin to configure it.">
						<FormRow disabled title="Settings unavailable" />
					</FormSection>
				)}
			</NativeForm>
		</>
	)
}
