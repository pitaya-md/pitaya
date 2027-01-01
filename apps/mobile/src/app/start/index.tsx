import { getStartupError } from "@/hooks/useMobileRuntime"
import { WelcomeScreen } from "@/features/onboarding/WelcomeScreen"

export default function StartIndex() {
	return <WelcomeScreen startupError={getStartupError()} />
}
