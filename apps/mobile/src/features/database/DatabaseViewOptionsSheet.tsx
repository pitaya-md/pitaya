import type { DatabaseView } from "@pitaya/properties/database"
import { DATABASE_EDITED_KEY, DATABASE_TITLE_KEY } from "@pitaya/properties/database"
import { Stack, useLocalSearchParams } from "expo-router"

import { FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import {
	describeFilter,
	groupableProperties,
	hasFilter,
	hideDoneFilter,
	mineFilter,
	propertyName,
	sameFilter,
	setFilter,
	sortableDateProperty,
} from "@/features/database/databaseFormat"
import { readParam } from "@/features/database/databaseNavigation"
import { type DatabaseViewModel, useDatabaseView } from "@/features/database/useDatabaseView"
import { FormPicker } from "@/features/importExport/FormFields"
import type { FormPickerOption } from "@/features/importExport/formFieldTypes"
import { HeaderActions } from "@/features/importExport/HeaderActions"
import { dismissSheet } from "@/features/navigation/routes"
import { triggerSelectionHaptic } from "@/utils/haptics"

const NONE = ""

function sortValue(key: string, dir: string): string {
	return `${dir}:${key}`
}

function sortOptions(model: DatabaseViewModel): FormPickerOption<string>[] {
	const current = model.activeView?.sort?.[0]
	const date = sortableDateProperty(model.resolved, model.roles)
	const options: FormPickerOption<string>[] = [
		{ label: "Manual", value: NONE },
		{ label: "Name, A to Z", value: sortValue(DATABASE_TITLE_KEY, "asc") },
		{ label: "Name, Z to A", value: sortValue(DATABASE_TITLE_KEY, "desc") },
		{ label: "Last edited", value: sortValue(DATABASE_EDITED_KEY, "desc") },
	]
	if (date) {
		options.push(
			{ label: `${date.name}, soonest first`, value: sortValue(date.key, "asc") },
			{ label: `${date.name}, latest first`, value: sortValue(date.key, "desc") },
		)
	}
	if (current && !options.some(({ value }) => value === sortValue(current.key, current.dir))) {
		options.push({
			label: `${propertyName(current.key, model.resolved)} ${current.dir === "desc" ? "↓" : "↑"}`,
			value: sortValue(current.key, current.dir),
		})
	}
	return options
}

function ArrangeSection({ model }: { model: DatabaseViewModel }) {
	const view = model.activeView
	const sort = view?.sort?.[0]
	const group = view?.group && model.resolved.byKey.has(view.group) ? view.group : NONE
	return (
		<FormSection>
			<FormPicker
				label="Sort"
				onChange={(value) => {
					triggerSelectionHaptic()
					const separator = value.indexOf(":")
					const dir = value.slice(0, separator) === "desc" ? "desc" : "asc"
					const key = value.slice(separator + 1)
					model.updateView((current) => ({
						...current,
						sort: value === NONE ? undefined : [{ dir, key }],
					}))
				}}
				options={sortOptions(model)}
				value={sort ? sortValue(sort.key, sort.dir) : NONE}
			/>
			<FormPicker
				label="Group"
				onChange={(value) => {
					triggerSelectionHaptic()
					model.updateView((current) => ({ ...current, group: value || undefined }))
				}}
				options={[
					{ label: "None", value: NONE },
					...groupableProperties(model.resolved).map((definition) => ({
						label: definition.name,
						value: definition.key,
					})),
				]}
				value={group}
			/>
		</FormSection>
	)
}

function FilterSection({ model }: { model: DatabaseViewModel }) {
	const view = model.activeView
	const presets = [hideDoneFilter(model.roles), mineFilter(model.roles)].filter(
		(filter): filter is NonNullable<typeof filter> => filter !== null,
	)
	const others = (view?.filters ?? []).filter(
		(filter) => !presets.some((preset) => sameFilter(preset, filter)),
	)
	const rows = [...presets, ...others]
	if (rows.length === 0) return null
	return (
		<FormSection title="Only show notes where">
			{rows.map((filter) => {
				const label = describeFilter(filter, model.resolved, model.authorConfig)
				return (
					<FormToggle
						key={`${filter.key}-${filter.op}-${JSON.stringify(filter.value)}`}
						onValueChange={(on) => {
							triggerSelectionHaptic()
							model.updateView((current) => setFilter(current, filter, on))
						}}
						title={`${label.property} ${label.operator}${label.value ? ` ${label.value}` : ""}`}
						value={hasFilter(view, filter)}
					/>
				)
			})}
		</FormSection>
	)
}

function toggleColumn(
	view: DatabaseView,
	allKeys: string[],
	key: string,
	on: boolean,
): DatabaseView {
	const shown = new Set(view.columns ?? allKeys)
	if (on) shown.add(key)
	else shown.delete(key)
	return { ...view, columns: allKeys.filter((item) => shown.has(item)) }
}

function PropertiesSection({ model }: { model: DatabaseViewModel }) {
	const view = model.activeView
	const allKeys = model.resolved.properties.map((definition) => definition.key)
	const shown = new Set(view?.columns ?? allKeys)
	if (allKeys.length === 0) {
		return (
			<FormSection footer="This database has no properties yet. Add one from any note.">
				{null}
			</FormSection>
		)
	}
	return (
		<FormSection title="Show properties">
			{model.resolved.properties.map((definition) => (
				<FormToggle
					key={definition.key}
					onValueChange={(on) => {
						triggerSelectionHaptic()
						model.updateView((current) => toggleColumn(current, allKeys, definition.key, on))
					}}
					title={definition.name}
					value={shown.has(definition.key)}
				/>
			))}
		</FormSection>
	)
}

export function DatabaseViewOptionsSheet() {
	const params = useLocalSearchParams<{
		folderPath?: string | string[]
		viewId?: string | string[]
	}>()
	const model = useDatabaseView(readParam(params.folderPath) ?? "", readParam(params.viewId))

	return (
		<>
			<Stack.Screen options={{ title: model.activeView?.name ?? "View options" }} />
			<HeaderActions right={{ label: "Done", onPress: dismissSheet, primary: true }} />
			<NativeForm>
				{model.activeView ? (
					<>
						<ArrangeSection model={model} />
						<FilterSection model={model} />
						<PropertiesSection model={model} />
					</>
				) : (
					<FormSection footer="This database is still loading.">{null}</FormSection>
				)}
			</NativeForm>
		</>
	)
}
