import { getErrorMessage } from "@pitaya/core"
import {
	type PluginRecord,
	reportPluginOperationError,
	usePluginStore,
} from "@pitaya/plugin-host-core"
import { useMemo } from "react"

import { mobilePluginHost } from "@/bootstrap/pluginHost"
import { FormRow, FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import { openMarketplace, openMarketplaceEntry } from "@/features/marketplace/marketplaceNavigation"
import { openSettings } from "@/features/navigation/routes"
import {
	enablePluginWithConsent,
	PLUGINS_WARNING,
	setPluginsAllowed,
	usePluginsAllowed,
} from "@/features/plugins/pluginAccess"

async function setPluginEnabled(record: PluginRecord, enabled: boolean): Promise<void> {
	const pluginId = record.manifest.id
	try {
		if (enabled) {
			if (!(await enablePluginWithConsent(record))) return
		} else {
			await mobilePluginHost.disablePlugin(pluginId)
		}
		await mobilePluginHost.saveEnabledPlugins()
	} catch (cause) {
		reportPluginOperationError(enabled ? "enable" : "disable", pluginId, cause)
		toast(getErrorMessage(cause))
	}
}

function pluginToggle(record: PluginRecord) {
	return (
		<FormToggle
			key={record.manifest.id}
			onValueChange={(enabled) => void setPluginEnabled(record, enabled)}
			subtitle={
				record.status === "error" && record.error ? record.error : record.manifest.description
			}
			title={record.manifest.name}
			value={record.status === "enabled"}
		/>
	)
}

export function PluginsSettingsScreen() {
	const plugins = usePluginStore((state) => state.plugins)
	const settingsPages = usePluginStore((state) => state.settingsPages)
	const loadErrors = usePluginStore((state) => state.loadErrors)
	const isAllowed = usePluginsAllowed()
	const { core, community } = useMemo(() => {
		const records = Object.values(plugins)
		return {
			community: records.filter((record) => record.community),
			core: records.filter((record) => !record.community),
		}
	}, [plugins])
	const pages = settingsPages.filter((page) => page.schema)

	return (
		<NativeForm>
			<FormSection title="Core plugins">
				{core.length === 0 ? <FormRow disabled title="No core plugins loaded" /> : null}
				{core.map(pluginToggle)}
			</FormSection>
			<FormSection footer={PLUGINS_WARNING} title="Plugins from other people">
				<FormToggle
					onValueChange={(allowed) => void setPluginsAllowed(allowed)}
					title="Allow plugins from other people"
					value={isAllowed}
				/>
				{community.map(pluginToggle)}
				{Object.entries(loadErrors).map(([id, reason]) => (
					<FormRow
						destructive
						key={id}
						onPress={() => openMarketplaceEntry(id)}
						subtitle={reason}
						title={id}
					/>
				))}
				<FormRow chevron onPress={openMarketplace} title="Marketplace" />
			</FormSection>
			{pages.length > 0 ? (
				<FormSection title="Plugin settings">
					{pages.map((page) => (
						<FormRow
							chevron
							key={page.key}
							onPress={() => openSettings("plugin-settings", { pageKey: page.key })}
							title={page.title}
						/>
					))}
				</FormSection>
			) : null}
		</NativeForm>
	)
}
