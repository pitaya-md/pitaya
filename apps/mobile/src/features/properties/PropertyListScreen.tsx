import { FormRow, FormSection } from "@/components/ui/Form"
import { useProperties } from "@/features/properties/PropertiesContext"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import { propertyIcon } from "@/features/properties/propertyPresentation"
import { pushPropertyRoute } from "@/features/properties/propertyRoutes"

/** Values are edited in the note, so this list is about the properties themselves. */
export function PropertyListScreen() {
	const { automatic, shown } = useProperties()

	return (
		<PropertyScreen title="Properties">
			<FormSection>
				{shown.map((property) => (
					<FormRow
						chevron
						icon={propertyIcon(property)}
						key={property.key}
						onPress={() => pushPropertyRoute("edit", { key: property.key })}
						title={property.name}
						value={property.kindName}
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
					{automatic.map((property) => (
						<FormRow
							icon={propertyIcon(property)}
							key={property.key}
							title={property.name}
							value={property.text || "Empty"}
						/>
					))}
				</FormSection>
			) : null}
		</PropertyScreen>
	)
}
