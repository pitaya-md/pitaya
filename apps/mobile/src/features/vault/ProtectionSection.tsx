import { FormSection } from "@/components/ui/Form"
import { FormCheckRow } from "@/features/onboarding/FormControls"
import type { Protection } from "@/features/vault/serverVaults"

const options: { description: string; label: string; value: Protection }[] = [
	{
		description:
			"Whoever runs the server can read your notes. A forgotten password does not cost you them.",
		label: "Standard",
		value: "standard",
	},
	{
		description:
			"Only you and the people you invite can read your notes. Without the password and the recovery key, nobody can open them again.",
		label: "Private",
		value: "private",
	},
]

export function protectionLabel(protection: Protection): string {
	return protection === "private" ? "Private" : "Standard"
}

export function ProtectionSection({
	disabled,
	onChange,
	value,
}: {
	disabled?: boolean
	onChange: (value: Protection) => void
	value: Protection
}) {
	return (
		<FormSection footer="This can't be changed later." title="Protection">
			{options.map((option) => (
				<FormCheckRow
					checked={option.value === value}
					disabled={disabled}
					key={option.value}
					onPress={() => onChange(option.value)}
					subtitle={option.description}
					title={option.label}
				/>
			))}
		</FormSection>
	)
}
