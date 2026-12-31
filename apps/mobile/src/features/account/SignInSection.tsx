import { FormRow, FormSection } from "@/components/ui/Form"
import { presentSheet } from "@/features/navigation/routes"

export function SignInSection({ footer }: { footer: string }) {
	return (
		<FormSection footer={footer}>
			<FormRow
				icon={{ name: "circle-user", sf: "person.crop.circle" }}
				onPress={() => presentSheet("sign-in")}
				tint
				title="Sign in or create account"
			/>
		</FormSection>
	)
}
