import { KeysScreen } from "@/features/account/KeysScreen"
import { RequireAccount } from "@/features/account/RequireAccount"

export default function Route() {
	return (
		<RequireAccount>
			<KeysScreen />
		</RequireAccount>
	)
}
