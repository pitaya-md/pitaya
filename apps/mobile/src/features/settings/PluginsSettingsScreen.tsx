import { FormRow, FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import { openMarketplace, openMarketplaceEntry } from "@/features/marketplace/marketplaceNavigation"
import { openSettings } from "@/features/navigation/routes"
import {
	PLUGINS_WARNING,
	setPluginOn,
	setPluginsAllowed,
	usePluginsAllowed,
} from "@/features/plugins/pluginAccess"
import { hasPluginSettings, usePlugins } from "@/features/plugins/pluginsStore"
import type { VaultPlugin } from "../../../modules/pitaya-core"

function describe({ manifest, problem, waitsFor }: VaultPlugin): string {
	if (waitsFor) return "Waits for your permission. Turn it on to see what it asks for."
	return problem ?? manifest.description
}

export function PluginsSettingsScreen() {
	const plugins = usePlugins((store) => store.plugins)
	const broken = usePlugins((store) => store.broken)
	const isAllowed = usePluginsAllowed()
	const withSettings = plugins.filter(hasPluginSettings)

	return (
		<NativeForm>
			<FormSection footer={PLUGINS_WARNING} title="Plugins from other people">
				<FormToggle
					onValueChange={(allowed) => void setPluginsAllowed(allowed)}
					title="Allow plugins from other people"
					value={isAllowed}
				/>
				{isAllowed
					? plugins.map((plugin) => (
							<FormToggle
								key={plugin.manifest.id}
								onValueChange={(isOn) => void setPluginOn(plugin.manifest.id, isOn)}
								subtitle={describe(plugin)}
								title={plugin.manifest.name}
								value={plugin.isRunning}
							/>
						))
					: null}
				{isAllowed
					? broken.map(({ id, reason }) => (
							<FormRow
								destructive
								key={id}
								onPress={() => openMarketplaceEntry(id)}
								subtitle={reason}
								title={id}
							/>
						))
					: null}
				<FormRow chevron onPress={openMarketplace} title="Marketplace" />
			</FormSection>
			{withSettings.length > 0 ? (
				<FormSection title="Plugin settings">
					{withSettings.map(({ manifest }) => (
						<FormRow
							chevron
							key={manifest.id}
							onPress={() => openSettings("plugin-settings", { plugin: manifest.id })}
							title={manifest.name}
						/>
					))}
				</FormSection>
			) : null}
		</NativeForm>
	)
}
