import { getErrorMessage, useVaultStore } from "@pitaya/core"
import { getPlatform } from "@pitaya/platform"
import { usePluginStore } from "@pitaya/plugin-host-core"
import { useSettingsStore } from "@pitaya/settings"
import { Stack, useLocalSearchParams } from "expo-router"
import { useEffect } from "react"
import { ActivityIndicator } from "react-native"
import { mobilePluginHost } from "@/bootstrap/pluginHost"
import { EmptyState } from "@/components/ui/EmptyState"
import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { toast } from "@/features/feedback/useToast"
import {
	addTemplate,
	applyCommunityTheme,
	findTemplate,
	isTemplateInVault,
	openTemplate,
	useMarketplaceExtras,
} from "@/features/marketplace/marketplaceAdapter"
import type { MarketplaceTemplate } from "@/features/marketplace/marketplaceFixtures"
import {
	type MarketplaceEntryKind,
	openExternalUrl,
	openMarketplaceReadme,
} from "@/features/marketplace/marketplaceNavigation"
import {
	installItem,
	itemKey,
	openMarketplaceList,
	runForPage,
	uninstallItem,
	useMarketplace,
	useMarketplaceAnswer,
} from "@/features/marketplace/marketplaceStore"
import {
	enablePluginWithConsent,
	setPluginsAllowed,
	usePluginsAllowed,
} from "@/features/plugins/pluginAccess"
import type { MarketplaceItem, MarketplaceKind } from "../../../modules/pitaya-core"

const UNINSTALL_WARNINGS: Record<MarketplaceKind, string> = {
	plugin:
		"Its settings and everything that it stored for this vault are deleted too. You cannot undo this.",
	theme: "Its files are deleted. You cannot undo this.",
}

function readParam(value: string | string[] | undefined): string | null {
	const resolved = Array.isArray(value) ? value[0] : value
	return resolved ? resolved : null
}

function formatDate(milliseconds: number): string {
	return new Date(milliseconds).toLocaleDateString(undefined, {
		day: "numeric",
		month: "short",
		year: "numeric",
	})
}

async function confirmUninstall({ id, name }: MarketplaceItem, kind: MarketplaceKind) {
	const isConfirmed = await getPlatform().dialog.showConfirm({
		title: `Uninstall ${name}?`,
		message: UNINSTALL_WARNINGS[kind],
		destructive: true,
		confirmLabel: "Uninstall",
	})
	if (isConfirmed) await runForPage(kind, id, uninstallItem)
}

async function setPluginOn(id: string, isOn: boolean): Promise<void> {
	try {
		const record = usePluginStore.getState().plugins[id]
		if (!record) return
		if (!isOn) await mobilePluginHost.disablePlugin(id)
		else if (!(await enablePluginWithConsent(record))) return
		await mobilePluginHost.saveEnabledPlugins()
	} catch (cause) {
		toast(getErrorMessage(cause))
	}
}

function InstallRow({
	hasPlace,
	item,
	kind,
}: {
	hasPlace: boolean
	item: MarketplaceItem
	kind: MarketplaceKind
}) {
	const isAllowed = usePluginsAllowed()
	const hasVault = useVaultStore((state) => Boolean(state.vault))
	const isWorking = useMarketplace().working.has(itemKey(kind, item.id))
	const { canInstall, installed, listing, update } = item

	if (isWorking) return <FormRow disabled title={installed ? "Working…" : "Installing…"} />
	if (!hasVault) return <FormRow disabled title="Open a vault to install" />
	if (!hasPlace) {
		return <FormRow disabled title="Not available in a folder of another app yet" />
	}
	if (installed && !update) return null
	if (!listing || !canInstall) return <FormRow disabled title="Not available" />
	if (kind === "plugin" && !isAllowed) {
		return (
			<FormRow
				onPress={() => void setPluginsAllowed(true)}
				tint
				title="Allow plugins from other people"
			/>
		)
	}
	return (
		<FormRow
			onPress={() => void runForPage(kind, item.id, installItem)}
			tint
			title={update ? `Update to ${update}` : "Install"}
		/>
	)
}

function PluginSwitchRow({ id }: { id: string }) {
	const status = usePluginStore((state) => state.plugins[id]?.status)
	if (!status) return null
	return status === "enabled" ? (
		<FormRow onPress={() => void setPluginOn(id, false)} title="Turn off in this vault" />
	) : (
		<FormRow onPress={() => void setPluginOn(id, true)} tint title="Turn on…" />
	)
}

function ThemeUseRow({ theme }: { theme: string }) {
	const isUsed = useSettingsStore((state) => state.settings.appearance.theme === theme)
	return isUsed ? (
		<FormRow disabled title="In use" />
	) : (
		<FormRow onPress={() => applyCommunityTheme(theme)} tint title="Use theme" />
	)
}

/** What a person should know before they install or keep it. */
function NoticeSections({ item, kind }: { item: MarketplaceItem; kind: MarketplaceKind }) {
	const failure = useMarketplace().failures[itemKey(kind, item.id)]
	const isGone = !item.refusal && item.listing?.isAvailable === false
	return (
		<>
			{failure ? (
				<FormSection footer={failure}>
					<FormRow destructive title="That did not work" />
				</FormSection>
			) : null}
			{item.refusal ? (
				<FormSection footer={item.refusal}>
					<FormRow destructive title={item.installed ? "Blocked" : "Not available"} />
				</FormSection>
			) : null}
			{item.takenBack.map(({ reason, versions }) => (
				<FormSection footer={reason} key={versions.join()}>
					<FormRow destructive title={`Taken back: ${versions.join(", ")}`} />
				</FormSection>
			))}
			{isGone ? (
				<FormSection footer="It keeps working here, without updates.">
					<FormRow title="Its author took it down" />
				</FormSection>
			) : null}
		</>
	)
}

function ItemDetail({ id, kind }: { id: string; kind: MarketplaceKind }) {
	const { hasList, isAvailable, problem } = useMarketplace()
	const answer = useMarketplaceAnswer(`${kind} ${id}`, (core, vault) =>
		core.marketplaceItem(vault, kind, id),
	)
	const item = answer?.value

	useEffect(() => {
		void openMarketplaceList()
	}, [])

	if (!item) {
		const isLoading = isAvailable && (!answer || (!hasList && !problem))
		return isLoading ? (
			<ActivityIndicator style={{ marginTop: 32 }} />
		) : (
			<EmptyState
				description={hasList ? undefined : (problem ?? undefined)}
				title={kind === "plugin" ? "Plugin not found" : "Theme not found"}
			/>
		)
	}

	const { installed, listing } = item
	return (
		<>
			<Stack.Screen options={{ title: item.name }} />
			<NativeForm>
				<FormSection
					footer={
						listing && !listing.isSupported
							? `It needs Pitaya ${listing.requires} and may not work in this version.`
							: undefined
					}
				>
					<FormRow subtitle={item.author || undefined} title={item.description || item.name} />
					<InstallRow hasPlace={answer.hasPlace} item={item} kind={kind} />
					{installed && kind === "plugin" ? <PluginSwitchRow id={id} /> : null}
					{installed?.theme ? <ThemeUseRow theme={installed.theme} /> : null}
				</FormSection>
				<NoticeSections item={item} kind={kind} />
				{kind === "plugin" && listing ? (
					<FormSection
						footer="You decide when you turn it on, and only for this vault."
						title="What it asks for"
					>
						{listing.permissions.length > 0 ? (
							listing.permissions.map((permission) => (
								<FormRow key={permission} title={permission} />
							))
						) : (
							<FormRow title="No permissions" />
						)}
					</FormSection>
				) : null}
				<FormSection
					footer={listing ? undefined : "It is not in the marketplace."}
					title="Information"
				>
					{installed ? <FormRow title="Installed version" value={installed.version} /> : null}
					{listing ? (
						<>
							<FormRow title="Latest version" value={listing.version} />
							<FormRow title="Updated" value={formatDate(listing.published)} />
							<FormRow title="Downloads" value={listing.downloads.toLocaleString()} />
							<FormRow chevron onPress={() => openMarketplaceReadme(id, kind)} title="README" />
							<FormRow
								chevron
								onPress={() => void openExternalUrl(listing.source)}
								title="Source"
								value="GitHub"
							/>
						</>
					) : null}
				</FormSection>
				{installed ? (
					<FormSection>
						<FormRow
							destructive
							onPress={() => void confirmUninstall(item, kind)}
							title="Uninstall"
						/>
					</FormSection>
				) : null}
			</NativeForm>
		</>
	)
}

function TemplateDetail({ template }: { template: MarketplaceTemplate }) {
	const extras = useMarketplaceExtras()
	const inVault = isTemplateInVault(extras, template)
	const kindLabel = template.isDatabase ? "Database" : "Note"

	return (
		<>
			<Stack.Screen options={{ title: template.name }} />
			<NativeForm>
				<FormSection>
					<FormRow subtitle={`${template.author} · ${kindLabel} template`} title={template.lead} />
					{template.group === "team" ? (
						<FormRow onPress={() => openTemplate(template)} tint title="Use template" />
					) : inVault ? (
						<FormRow
							onPress={() => openTemplate(template)}
							tint
							title="Open"
							value={`In ${template.destination ?? "Templates"}`}
						/>
					) : (
						<FormRow onPress={() => addTemplate(template)} tint title="Add to vault" />
					)}
				</FormSection>
				<FormSection title="Preview">
					{template.preview.map(([name, value]) => (
						<FormRow key={name} title={name} value={value} />
					))}
				</FormSection>
				<FormSection footer="Adds Markdown files to your vault. No code runs." title="What’s added">
					{template.files.map((file) => (
						<FormRow key={file} title={file} />
					))}
				</FormSection>
				<FormSection title="Information">
					<FormRow title="Version" value={template.version} />
					<FormRow title="Updated" value={template.updated} />
					<FormRow title="Includes" value={template.includes} />
					<FormRow title="Source" value={template.source} />
				</FormSection>
			</NativeForm>
		</>
	)
}

export function MarketplaceDetailScreen() {
	const params = useLocalSearchParams<{ id?: string | string[]; kind?: string | string[] }>()
	const id = readParam(params.id) ?? ""
	const kind = (readParam(params.kind) ?? "plugin") as MarketplaceEntryKind

	if (kind === "template") {
		const template = findTemplate(id)
		return template ? (
			<TemplateDetail template={template} />
		) : (
			<EmptyState title="Template not found" />
		)
	}
	return <ItemDetail id={id} key={`${kind} ${id}`} kind={kind} />
}
