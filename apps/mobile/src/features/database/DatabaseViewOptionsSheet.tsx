import { Stack, useLocalSearchParams } from "expo-router"

import { FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import { readParam } from "@/features/database/databaseNavigation"
import { type OpenDatabase, useDatabase } from "@/features/database/useDatabase"
import { FormPicker } from "@/features/importExport/FormFields"
import { HeaderActions } from "@/features/importExport/HeaderActions"
import { dismissSheet } from "@/features/navigation/routes"
import type { DatabaseSort } from "@/platform/databases"
import { triggerSelectionHaptic } from "@/utils/haptics"

const NONE = ""

function sortValue({ isDescending, key }: DatabaseSort): string {
	return `${isDescending ? "desc" : "asc"}:${key}`
}

function ArrangeSection({ database }: { database: OpenDatabase }) {
	const { group, groupChoices, sort, sortChoices } = database.page
	return (
		<FormSection>
			<FormPicker
				label="Sort"
				onChange={(value) => {
					triggerSelectionHaptic()
					const choice = sortChoices.find((item) => sortValue(item.sort) === value)
					database.setSort(choice?.sort ?? null)
				}}
				options={[
					{ label: "Manual", value: NONE },
					...sortChoices.map((choice) => ({
						label: choice.label,
						value: sortValue(choice.sort),
					})),
				]}
				value={sort ? sortValue(sort) : NONE}
			/>
			<FormPicker
				label="Group"
				onChange={(value) => {
					triggerSelectionHaptic()
					database.setGroup(value || null)
				}}
				options={[
					{ label: "None", value: NONE },
					...groupChoices.map(({ key, name }) => ({ label: name, value: key })),
				]}
				value={group ?? NONE}
			/>
		</FormSection>
	)
}

function FilterSection({ database }: { database: OpenDatabase }) {
	const { filters } = database.page
	if (filters.length === 0) return null
	return (
		<FormSection title="Only show notes where">
			{filters.map((filter) => (
				<FormToggle
					key={JSON.stringify(filter.filter)}
					onValueChange={(isOn) => {
						triggerSelectionHaptic()
						database.setFilter(filter, isOn)
					}}
					title={filter.label}
					value={filter.isOn}
				/>
			))}
		</FormSection>
	)
}

function PropertiesSection({ database }: { database: OpenDatabase }) {
	const { columns, properties } = database.page
	const shown = new Set(columns.map((column) => column.key))
	if (properties.length === 0) {
		return (
			<FormSection footer="This database has no properties yet. Add one from any note.">
				{null}
			</FormSection>
		)
	}
	return (
		<FormSection title="Show properties">
			{properties.map(({ key, name }) => (
				<FormToggle
					key={key}
					onValueChange={(isShown) => {
						triggerSelectionHaptic()
						database.setColumn(key, isShown)
					}}
					title={name}
					value={shown.has(key)}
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
	const { page, ...actions } = useDatabase(
		readParam(params.folderPath) ?? "",
		readParam(params.viewId),
	)
	const database = page ? { ...actions, page } : null

	return (
		<>
			<Stack.Screen options={{ title: page?.view.name ?? "View options" }} />
			<HeaderActions right={{ label: "Done", onPress: dismissSheet, primary: true }} />
			<NativeForm>
				{database ? (
					<>
						<ArrangeSection database={database} />
						<FilterSection database={database} />
						<PropertiesSection database={database} />
					</>
				) : (
					<FormSection footer="This database is still loading.">{null}</FormSection>
				)}
			</NativeForm>
		</>
	)
}
