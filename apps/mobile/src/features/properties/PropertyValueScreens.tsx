import { getPlatform } from "@pitaya/platform"
import { useEffect, useRef, useState } from "react"

import { FormRow, FormSection } from "@/components/ui/Form"
import type { SymbolName } from "@/components/ui/Symbol"
import { getCollabVaultName, listVaultMembers } from "@/features/collab/collabAdapter"
import { toast } from "@/features/feedback/useToast"
import { useRouteProperty } from "@/features/properties/PropertiesContext"
import { PropertyDatePicker, PropertyTextField } from "@/features/properties/PropertyControls"
import type { PropertyKeyboard } from "@/features/properties/propertyControlTypes"
import { popPropertyRoute, pushPropertyRoute } from "@/features/properties/propertyRoutes"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import type { NoteProperty, PropertyBase } from "@/platform/properties"
import { toLocalDate } from "@/platform/tasks"

const SELECTED_ICON: SymbolName = { name: "circle-check", sf: "checkmark.circle.fill" }
const UNSELECTED_ICON: SymbolName = { name: "circle", sf: "circle" }

function keyboardFor(base: PropertyBase): PropertyKeyboard {
	switch (base) {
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
	properties,
	property,
}: {
	properties: NoteProperties
	property: NoteProperty
}) {
	return (
		<FormSection>
			<FormRow
				chevron
				icon={{ name: "slider-3", sf: "slider.horizontal.3" }}
				onPress={() => pushPropertyRoute("edit", { key: property.key })}
				title="Edit property"
			/>
			<FormRow
				destructive
				icon={{ name: "trash", sf: "trash" }}
				onPress={() => {
					void properties.remove(property).then((removed) => {
						if (removed) popPropertyRoute()
					})
				}}
				title="Remove from this note"
			/>
		</FormSection>
	)
}

function TextValueForm({
	properties,
	property,
}: {
	properties: NoteProperties
	property: NoteProperty
}) {
	const [initialValue] = useState(property.draft)
	const [error, setError] = useState<string | null>(null)
	const [link, setLink] = useState(initialValue)
	const committedRef = useRef(initialValue)
	const latestRef = useRef(initialValue)
	const targetRef = useRef({ properties, property })
	const { base } = property

	async function commit(value: string) {
		latestRef.current = value
		if (value === committedRef.current) return
		const previous = committedRef.current
		committedRef.current = value
		const message = await properties.type(property, value)
		if (message && committedRef.current === value) committedRef.current = previous
		if (latestRef.current === value) setError(message)
	}

	useEffect(() => {
		targetRef.current = { properties, property }
	})

	useEffect(() => {
		const latest = latestRef
		const committed = committedRef
		const target = targetRef
		return () => {
			if (latest.current === committed.current) return
			void target.current.properties
				.type(target.current.property, latest.current)
				.then((message) => {
					if (message) toast(message)
				})
		}
	}, [])

	return (
		<>
			<FormSection footer={error ?? undefined}>
				<PropertyTextField
					autoFocus={!initialValue}
					initialValue={initialValue}
					keyboard={keyboardFor(base)}
					onChangeText={(value) => {
						latestRef.current = value
						setLink(value)
						setError(null)
					}}
					onCommit={(value) => void commit(value)}
					placeholder="Empty"
				/>
			</FormSection>
			{base === "url" && link.trim() ? (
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
			<PropertyFooterSection properties={properties} property={property} />
		</>
	)
}

export function PropertyValueScreen() {
	const { properties, property } = useRouteProperty()
	return (
		<PropertyScreen title={property?.name ?? "Property"}>
			{property ? (
				<TextValueForm key={property.key} properties={properties} property={property} />
			) : null}
		</PropertyScreen>
	)
}

export function PropertySelectScreen() {
	const { properties, property } = useRouteProperty()
	const [draft, setDraft] = useState("")
	const [fieldVersion, setFieldVersion] = useState(0)
	if (!property) return <PropertyScreen title="Property" />
	const { options } = property
	const selectedIds = new Set(property.values.map(({ id }) => id))
	const label = draft.trim()
	const normalized = label.toLocaleLowerCase()
	const filtered = normalized
		? options.filter((option) => option.label.toLocaleLowerCase().includes(normalized))
		: options
	const canCreate =
		Boolean(label) && !options.some((option) => option.label.toLocaleLowerCase() === normalized)

	async function createOption(selected: NoteProperty) {
		const option = await properties.change(selected, { addOption: label })
		if (!option) return
		await properties.edit(selected, { choose: option })
		setDraft("")
		setFieldVersion((version) => version + 1)
	}

	return (
		<PropertyScreen title={property.name}>
			<FormSection>
				<PropertyTextField
					key={fieldVersion}
					onChangeText={setDraft}
					onSubmit={() => {
						if (canCreate) void createOption(property)
					}}
					placeholder="Search or create an option"
				/>
			</FormSection>
			<FormSection>
				{canCreate ? (
					<FormRow
						icon={{ name: "plus", sf: "plus" }}
						onPress={() => void createOption(property)}
						tint
						title={`Create "${label}"`}
					/>
				) : null}
				{filtered.map((option) => (
					<FormRow
						icon={selectedIds.has(option.id) ? SELECTED_ICON : UNSELECTED_ICON}
						key={option.id}
						onPress={() => void properties.edit(property, { choose: option.id })}
						title={option.label}
					/>
				))}
			</FormSection>
			<PropertyFooterSection properties={properties} property={property} />
		</PropertyScreen>
	)
}

export function PropertyPersonScreen() {
	const { properties, property } = useRouteProperty()
	if (!property) return <PropertyScreen title="Property" />
	const selected = new Set(property.values.map(({ id }) => id))

	return (
		<PropertyScreen title={property.name}>
			<FormSection title={`Members of ${getCollabVaultName()}`}>
				{listVaultMembers().map((person) => (
					<FormRow
						icon={selected.has(person.id) ? SELECTED_ICON : UNSELECTED_ICON}
						key={person.id}
						onPress={() => void properties.edit(property, { choose: person.id })}
						subtitle={person.email || undefined}
						title={person.name}
					/>
				))}
			</FormSection>
			<PropertyFooterSection properties={properties} property={property} />
		</PropertyScreen>
	)
}

export function PropertyDateScreen() {
	const { properties, property } = useRouteProperty()
	if (!property) return <PropertyScreen title="Property" />
	const { day } = property

	return (
		<PropertyScreen title={property.name}>
			<FormSection footer={property.text || "No date"}>
				<PropertyDatePicker
					onChange={(date) => void properties.edit(property, { set: toLocalDate(date) })}
					value={day ? new Date(`${day}T00:00:00`) : null}
				/>
			</FormSection>
			<PropertyFooterSection properties={properties} property={property} />
		</PropertyScreen>
	)
}
