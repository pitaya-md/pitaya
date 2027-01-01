import { RequireAccount } from "@/features/account/RequireAccount"
import { GetVaultScreen } from "@/features/onboarding/GetVaultScreen"

export default function Route() {
	return (
		<RequireAccount>
			<GetVaultScreen />
		</RequireAccount>
	)
}
