import { FormRow, FormSection, FormToggle } from "@/components/ui/Form"
import { useRouteProperty } from "@/features/properties/PropertiesContext"
import { PropertyPicker, PropertyTextField } from "@/features/properties/PropertyControls"
import {
	COLOR_OPTIONS,
	propertyIcon,
	useCreatableTypes,
} from "@/features/properties/propertyPresentation"
import { popPropertyRoute, pushPropertyRoute } from "@/features/properties/propertyRoutes"
import { PropertyScreen } from "@/features/properties/PropertyScreen"

const REMOVE_ICON = { name: "trash", sf: "trash" } as const

function usageLabel(count: number): string {
	return `Used in ${count} ${count === 1 ? "note" : "notes"}.`
}

export function PropertyEditScreen() {
	const { properties, property } = useRouteProperty()
	const types = useCreatableTypes()
	if (!property) return <PropertyScreen title="Property" />
	const usage = properties.usageFor(property.key).notes
	const typeOptions: { label: string; value: string }[] = types.map((item) => ({
		label: item.label,
		value: item.type,
	}))
	if (!typeOptions.some((option) => option.value === property.kind)) {
		typeOptions.push({ label: property.kindName, value: property.kind })
	}
	const { options } = property

	return (
		<PropertyScreen title="Edit property">
			<FormSection footer={`${usageLabel(usage)} Name and type apply to every note.`}>
				<PropertyTextField
					initialValue={property.name}
					key={property.key}
					label="Name"
					onCommit={(value) => {
						const name = value.trim()
						if (name && name !== property.name) void properties.change(property, { rename: name })
					}}
					placeholder="Name"
				/>
				<PropertyPicker
					icon={propertyIcon(property)}
					onChange={(type) => {
						if (type !== property.kind) void properties.change(property, { kind: type })
					}}
					options={typeOptions}
					title="Type"
					value={property.kind}
				/>
				{property.base === "select" || property.base === "person" ? (
					<FormToggle
						onValueChange={(holdsMany) => void properties.change(property, { holdsMany })}
						title="Allow multiple values"
						value={property.holdsMany}
					/>
				) : null}
				<FormToggle
					onValueChange={(hidesEmpty) => void properties.change(property, { hidesEmpty })}
					title="Hide when empty"
					value={property.hidesEmpty}
				/>
			</FormSection>
			{options.length > 0 ? (
				<FormSection title="Options">
					{options.map((option) => (
						<FormRow
							chevron
							key={option.id}
							onPress={() =>
								pushPropertyRoute("option", { key: property.key, optionId: option.id })
							}
							title={option.label}
						/>
					))}
				</FormSection>
			) : null}
			<FormSection>
				<FormRow
					destructive
					icon={REMOVE_ICON}
					onPress={() => {
						void properties.remove(property).then((removed) => {
							if (removed) popPropertyRoute()
						})
					}}
					title="Remove from this note"
				/>
			</FormSection>
		</PropertyScreen>
	)
}

export function PropertyOptionScreen() {
	const { optionId, properties, property } = useRouteProperty()
	const option = property?.options.find((candidate) => candidate.id === optionId)
	if (!property || !option) return <PropertyScreen title="Property" />
	const used = properties.usageFor(property.key).values[option.id] ?? 0
	const colorOptions = option.color.startsWith("#")
		? [...COLOR_OPTIONS, { color: option.color, label: "Custom" }]
		: COLOR_OPTIONS

	return (
		<PropertyScreen title="Edit option">
			<FormSection footer={usageLabel(used)}>
				<PropertyTextField
					initialValue={option.label}
					key={option.id}
					label="Name"
					onCommit={(value) => {
						const name = value.trim()
						if (name && name !== option.label) {
							void properties.change(property, { renameOption: { name, option: option.id } })
						}
					}}
					placeholder="Name"
				/>
				<PropertyPicker
					icon={{ name: "palette", sf: "paintpalette" }}
					onChange={(color) => {
						void properties.change(property, { colorOption: { color, option: option.id } })
					}}
					options={colorOptions.map((item) => ({ label: item.label, value: item.color }))}
					title="Colour"
					value={option.color}
				/>
			</FormSection>
			<FormSection>
				<FormRow
					destructive
					icon={REMOVE_ICON}
					onPress={() => {
						void properties.change(property, { removeOption: option.id }).then((changed) => {
							if (changed !== undefined) popPropertyRoute()
						})
					}}
					title="Delete option"
				/>
			</FormSection>
		</PropertyScreen>
	)
}
