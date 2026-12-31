import { getPlatform } from "@pitaya/platform"
import {
	createPropertyOption,
	getPropertyValueList,
	getSortedPropertyOptions,
	type PropertyDefinition,
	parsePropertyDate,
	serializePropertyDate,
	togglePropertyValue,
} from "@pitaya/properties"
import { useEffect, useRef, useState } from "react"

import { FormRow, FormSection } from "@/components/ui/Form"
import type { SymbolName } from "@/components/ui/Symbol"
import { getCollabVaultName, listVaultMembers } from "@/features/collab/collabAdapter"
import { toast } from "@/features/feedback/useToast"
import { useRouteDefinition } from "@/features/properties/PropertiesContext"
import { PropertyDatePicker, PropertyTextField } from "@/features/properties/PropertyControls"
import type { PropertyKeyboard } from "@/features/properties/propertyControlTypes"
import { formatDate, getBaseType } from "@/features/properties/propertyPresentation"
import { popPropertyRoute, pushPropertyRoute } from "@/features/properties/propertyRoutes"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import { commitPropertyText, propertyDraft } from "@/features/properties/propertyText"
import type { NoteProperties } from "@/features/properties/useNoteProperties"

const SELECTED_ICON: SymbolName = { name: "circle-check", sf: "checkmark.circle.fill" }
const UNSELECTED_ICON: SymbolName = { name: "circle", sf: "circle" }

function keyboardFor(baseType: string): PropertyKeyboard {
	switch (baseType) {
		case "number":
			return "number"
		case "email":
			return "email"
		case "url":
			return "url"
		case "phone":
			return "phone"
		default:
			return "default"
	}
}

export function PropertyFooterSection({
	definition,
	properties,
}: {
	definition: PropertyDefinition
	properties: NoteProperties
}) {
	return (
		<FormSection>
			<FormRow
				chevron
				icon={{ name: "slider-3", sf: "slider.horizontal.3" }}
				onPress={() => pushPropertyRoute("edit", { key: definition.key })}
				title="Edit property"
			/>
			<FormRow
				destructive
				icon={{ name: "trash", sf: "trash" }}
				onPress={() => {
					void properties.removeValue(definition).then((removed) => {
						if (removed) popPropertyRoute()
					})
				}}
				title="Remove from this note"
			/>
		</FormSection>
	)
}

function TextValueForm({
	definition,
	properties,
}: {
	definition: PropertyDefinition
	properties: NoteProperties
}) {
	const initialValue = propertyDraft(properties.persistedMeta[definition.key])
	const [error, setError] = useState<string | null>(null)
	const [link, setLink] = useState(initialValue)
	const committedRef = useRef(initialValue)
	const latestRef = useRef(initialValue)
	const targetRef = useRef({ definition, properties })
	const baseType = getBaseType(definition)

	function commit(value: string) {
		latestRef.current = value
		if (value === committedRef.current) return
		const message = commitPropertyText(properties, definition, value)
		setError(message)
		if (!message) committedRef.current = value
	}

	useEffect(() => {
		targetRef.current = { definition, properties }
	})

	useEffect(() => {
		const latest = latestRef
		const committed = committedRef
		const target = targetRef
		return () => {
			if (latest.current === committed.current) return
			commitPropertyText(target.current.properties, target.current.definition, latest.current)
		}
	}, [])

	return (
		<>
			<FormSection footer={error ?? undefined}>
				<PropertyTextField
					autoFocus={!initialValue}
					initialValue={initialValue}
					keyboard={keyboardFor(baseType)}
					onChangeText={(value) => {
						latestRef.current = value
						setLink(value)
						setError(null)
					}}
					onCommit={commit}
					placeholder="Empty"
				/>
			</FormSection>
			{baseType === "url" && link.trim() ? (
				<FormSection>
					<FormRow
						icon={{ name: "globe", sf: "safari" }}
						onPress={() => void getPlatform().app.openExternalUrl(link.trim())}
						title="Open link"
					/>
					<FormRow
						icon={{ name: "copy", sf: "doc.on.doc" }}
						onPress={() => {
							void getPlatform()
								.clipboard.writeText(link.trim())
								.then(() => toast("Copied link"))
						}}
						title="Copy link"
					/>
				</FormSection>
			) : null}
			<PropertyFooterSection definition={definition} properties={properties} />
		</>
	)
}

export function PropertyValueScreen() {
	const { definition, properties } = useRouteDefinition()
	return (
		<PropertyScreen title={definition?.name ?? "Property"}>
			{definition ? (
				<TextValueForm definition={definition} key={definition.id} properties={properties} />
			) : null}
		</PropertyScreen>
	)
}

export function PropertySelectScreen() {
	const { definition, properties } = useRouteDefinition()
	const [draft, setDraft] = useState("")
	const [fieldVersion, setFieldVersion] = useState(0)
	if (!definition) return <PropertyScreen title="Property" />
	const options = getSortedPropertyOptions(definition)
	const current = properties.persistedMeta[definition.key]
	const selectedIds = new Set(getPropertyValueList(current).map(String))
	const label = draft.trim()
	const normalized = label.toLocaleLowerCase()
	const filtered = normalized
		? options.filter((option) => option.label.toLocaleLowerCase().includes(normalized))
		: options
	const canCreate =
		Boolean(label) && !options.some((option) => option.label.toLocaleLowerCase() === normalized)

	function toggle(selected: PropertyDefinition, optionId: string) {
		void properties.setValue(selected, togglePropertyValue(selected, current, optionId))
	}

	async function createOption(selected: PropertyDefinition) {
		const option = createPropertyOption(label, selected.options)
		const next = { ...selected, options: [...(selected.options ?? []), option] }
		if (!(await properties.saveDefinition(next))) return
		await properties.setValue(next, togglePropertyValue(next, current, option.id))
		setDraft("")
		setFieldVersion((version) => version + 1)
	}

	return (
		<PropertyScreen title={definition.name}>
			<FormSection>
				<PropertyTextField
					key={fieldVersion}
					onChangeText={setDraft}
					onSubmit={() => {
						if (canCreate) void createOption(definition)
					}}
					placeholder="Search or create an option"
				/>
			</FormSection>
			<FormSection>
				{canCreate ? (
					<FormRow
						icon={{ name: "plus", sf: "plus" }}
						onPress={() => void createOption(definition)}
						tint
						title={`Create "${label}"`}
					/>
				) : null}
				{filtered.map((option) => (
					<FormRow
						icon={selectedIds.has(option.id) ? SELECTED_ICON : UNSELECTED_ICON}
						key={option.id}
						onPress={() => toggle(definition, option.id)}
						title={option.label}
					/>
				))}
			</FormSection>
			<PropertyFooterSection definition={definition} properties={properties} />
		</PropertyScreen>
	)
}

export function PropertyPersonScreen() {
	const { definition, properties } = useRouteDefinition()
	if (!definition) return <PropertyScreen title="Property" />
	const authorConfig = properties.authorConfig
	const people =
		authorConfig.variant === "person"
			? authorConfig.options.map((person) => ({
					id: person.id,
					name: person.label,
					email: person.email ?? "",
				}))
			: listVaultMembers().map((person) => ({
					id: person.id,
					name: person.name,
					email: person.email,
				}))
	const current = properties.persistedMeta[definition.key]
	const selected = new Set(getPropertyValueList(current).map(String))
	const multiple = { ...definition, multiple: true }

	return (
		<PropertyScreen title={definition.name}>
			<FormSection title={`Members of ${getCollabVaultName()}`}>
				{people.map((person) => (
					<FormRow
						icon={selected.has(person.id) ? SELECTED_ICON : UNSELECTED_ICON}
						key={person.id}
						onPress={() =>
							void properties.setValue(
								definition,
								togglePropertyValue(multiple, current, person.id),
							)
						}
						subtitle={person.email || undefined}
						title={person.name}
					/>
				))}
			</FormSection>
			<PropertyFooterSection definition={definition} properties={properties} />
		</PropertyScreen>
	)
}

export function PropertyDateScreen() {
	const { definition, properties } = useRouteDefinition()
	if (!definition) return <PropertyScreen title="Property" />
	const value = properties.persistedMeta[definition.key]
	const selected = parsePropertyDate(value) ?? null

	return (
		<PropertyScreen title={definition.name}>
			<FormSection footer={formatDate(value) ?? "No date"}>
				<PropertyDatePicker
					onChange={(date) => void properties.setValue(definition, serializePropertyDate(date))}
					value={selected}
				/>
			</FormSection>
			<PropertyFooterSection definition={definition} properties={properties} />
		</PropertyScreen>
	)
}
