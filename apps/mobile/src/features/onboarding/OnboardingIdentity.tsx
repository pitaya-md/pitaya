import { FormSection, NativeForm } from "@/components/ui/Form"
import { FormButton, FormHeader, FormTextField } from "@/features/onboarding/FormControls"

export function OnboardingIdentity({
	fieldKey,
	initialName,
	name,
	onBack,
	onChangeName,
	onContinue,
	showTitle,
}: {
	fieldKey: string
	initialName: string
	name: string
	onBack?: () => void
	onChangeName: (name: string) => void
	onContinue: () => void
	showTitle: boolean
}) {
	const canContinue = name.trim().length > 0
	return (
		<NativeForm>
			{showTitle ? (
				<FormSection>
					<FormHeader title="New vault" />
				</FormSection>
			) : null}
			<FormSection title="Name">
				<FormTextField
					autoCapitalize="words"
					defaultValue={initialName}
					key={fieldKey}
					label="Vault name"
					onChangeText={onChangeName}
					onSubmit={canContinue ? onContinue : undefined}
					placeholder="Vault name"
				/>
			</FormSection>
			<FormSection>
				<FormButton disabled={!canContinue} label="Continue" onPress={onContinue} />
				{onBack ? <FormButton label="Back" onPress={onBack} variant="plain" /> : null}
			</FormSection>
		</NativeForm>
	)
}
