import { router } from "expo-router"

import { HeaderIconButton } from "@/components/ui/HeaderIconButton"

export function HeaderBackButton() {
	return (
		<HeaderIconButton
			accessibilityLabel="Back"
			icon={{ name: "chevron-left", sf: "chevron.left" }}
			onPress={() => router.back()}
		/>
	)
}

export function androidHeaderLeft({ canGoBack }: { canGoBack?: boolean }) {
	return canGoBack ? <HeaderBackButton /> : null
}
