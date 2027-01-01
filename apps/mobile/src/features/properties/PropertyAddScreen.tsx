import { useState } from "react"

import { FormRow, FormSection } from "@/components/ui/Form"
import { useProperties } from "@/features/properties/PropertiesContext"
import { PropertyTextField } from "@/features/properties/PropertyControls"
import {
	AUTOMATIC_CREATABLE,
	type AutomaticType,
	CREATABLE_TYPES,
	type CreatableType,
	propertyIcon,
	routeForBase,
} from "@/features/properties/propertyPresentation"
import { popPropertyRoute, replacePropertyRoute } from "@/features/properties/propertyRoutes"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import type { PropertyBase } from "@/platform/properties"

function openValue(key: string, base: PropertyBase | null) {
	const route = base && routeForBase(base)
	if (!route) popPropertyRoute()
	else replacePropertyRoute(route, { key })
}

export function PropertyAddScreen() {
	const properties = useProperties()
	const [query, setQuery] = useState("")
	const normalized = query.trim().toLocaleLowerCase()
	const suggestions = properties.others.filter(
		({ isOnNote, name }) => !isOnNote && name.toLocaleLowerCase().includes(normalized),
	)
	const createName = query.trim() || "Property"

	async function createProperty(type: string, base: PropertyBase | null) {
		const key = await properties.define(createName, type)
		if (key) openValue(key, base)
	}

	function typeRows(items: (AutomaticType | CreatableType)[], isAutomatic = false) {
		return items.map((item) => (
			<FormRow
				icon={item.icon}
				key={item.type}
				onPress={() =>
					void createProperty(item.type, isAutomatic ? null : (item.type as PropertyBase))
				}
				title={item.label}
			/>
		))
	}

	return (
		<PropertyScreen title="Add property">
			<FormSection>
				<PropertyTextField autoFocus onChangeText={setQuery} placeholder="Property name" />
			</FormSection>
			{suggestions.length > 0 ? (
				<FormSection title="In this vault">
					{suggestions.map((property) => {
						const usage = properties.usageFor(property.key).notes
						return (
							<FormRow
								icon={propertyIcon(property)}
								key={property.key}
								onPress={() => {
									properties.reveal(property.key)
									openValue(property.key, property.base)
								}}
								subtitle={
									usage > 0
										? `${property.kindName} · ${usage} ${usage === 1 ? "note" : "notes"}`
										: property.kindName
								}
								title={property.name}
							/>
						)
					})}
				</FormSection>
			) : null}
			<FormSection title={normalized ? `Create "${createName}" as` : "Type"}>
				{typeRows(CREATABLE_TYPES)}
			</FormSection>
			<FormSection title="Automatic">{typeRows(AUTOMATIC_CREATABLE, true)}</FormSection>
		</PropertyScreen>
	)
}
