import { Stack } from "expo-router"
import type { ReactNode } from "react"

import { NativeForm } from "@/components/ui/Form"
import { HeaderActions } from "@/features/importExport/HeaderActions"
import { dismissSheet } from "@/features/navigation/routes"

/** Every step of the sheet has Done, so a person returns to the note from any of them. */
export function PropertyScreen({ children, title }: { children?: ReactNode; title: string }) {
	return (
		<>
			<Stack.Screen options={{ title }} />
			<HeaderActions right={{ label: "Done", onPress: dismissSheet, primary: true }} />
			<NativeForm>{children}</NativeForm>
		</>
	)
}
