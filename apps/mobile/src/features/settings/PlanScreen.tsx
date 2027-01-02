import { FormRow, FormSection, NativeForm } from "@/components/ui/Form"
import { usePlanLabel } from "@/features/billing/billingAdapter"
import { DRAGON_PLAN as plan } from "@/features/billing/billingPlan"
import { selectPurchaseProvider } from "@/features/billing/purchaseProvider"
import { toast } from "@/features/feedback/useToast"
import { getErrorMessage } from "@/utils/reportAppError"

async function upgrade(): Promise<void> {
	try {
		const result = await selectPurchaseProvider().purchase("hosted-sync")
		if (result === "purchased") toast("Dragon is active")
		else if (result === "pending") toast("Checking your purchase…")
	} catch (error) {
		toast(getErrorMessage(error))
	}
}

export function PlanScreen() {
	const planLabel = usePlanLabel()

	return (
		<NativeForm>
			<FormSection footer={plan.tagline}>
				<FormRow subtitle={plan.body} title={plan.headline} />
				<FormRow title="Current plan" value={planLabel} />
				<FormRow title={plan.name} value={`${plan.price} ${plan.period}`} />
			</FormSection>
			<FormSection footer={`${plan.selfHostingNote}\n${plan.purchaseNote}`}>
				<FormRow onPress={() => void upgrade()} tint title={plan.cta} />
			</FormSection>
		</NativeForm>
	)
}
