import { RequireAccount } from "@/features/account/RequireAccount"
import { ProtectionScreen } from "@/features/onboarding/ProtectionScreen"

export default function Route() {
	return (
		<RequireAccount>
			<ProtectionScreen />
		</RequireAccount>
	)
}
