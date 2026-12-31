import { isResolvedPropertyActor } from "@pitaya/properties"

import { FormRow, FormSection } from "@/components/ui/Form"
import { useProperties } from "@/features/properties/PropertiesContext"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import {
	AUTOMATIC_TYPES,
	formatDate,
	formatPropertyValue,
	getTypeIcon,
	getTypeLabel,
} from "@/features/properties/propertyPresentation"
import { pushPropertyRoute } from "@/features/properties/propertyRoutes"
import { visiblePropertyDefinitions } from "@/features/properties/visibleProperties"

/** Values are edited in the note, so this list is about the properties themselves. */
export function PropertyListScreen() {
	const properties = useProperties()
	const definitions = visiblePropertyDefinitions(properties)
	const automatic = properties.schema.properties.filter((definition) =>
		AUTOMATIC_TYPES.has(definition.type),
	)

	return (
		<PropertyScreen title="Properties">
			<FormSection>
				{definitions.map((definition) => (
					<FormRow
						chevron
						icon={getTypeIcon(definition.type)}
						key={definition.key}
						onPress={() => pushPropertyRoute("edit", { key: definition.key })}
						title={definition.name}
						value={getTypeLabel(definition.type)}
					/>
				))}
				<FormRow
					icon={{ name: "plus", sf: "plus" }}
					onPress={() => pushPropertyRoute("add")}
					tint
					title="Add property"
				/>
			</FormSection>
			{automatic.length > 0 ? (
				<FormSection footer="Set by Pitaya. Read-only." title="Automatic">
					{automatic.map((definition) => {
						const value = properties.resolvedMeta[definition.key]
						const label = isResolvedPropertyActor(value)
							? value.label
							: (formatDate(value) ?? formatPropertyValue(definition, value))
						return (
							<FormRow
								icon={getTypeIcon(definition.type)}
								key={definition.key}
								title={definition.name}
								value={label}
							/>
						)
					})}
				</FormSection>
			) : null}
		</PropertyScreen>
	)
}
