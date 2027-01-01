import { router } from "expo-router"
import { useState } from "react"

import { StepField, StepNote, StepScreen } from "@/components/ui/StepScreen"
import { chooseServer } from "@/features/account/accountServer"
import { describeProblem } from "@/features/account/problems"

export function ServerScreen() {
	const [address, setAddress] = useState("")
	const [busy, setBusy] = useState(false)
	const [problem, setProblem] = useState<string | null>(null)

	async function connect() {
		if (busy || !address.trim()) return
		setBusy(true)
		setProblem(null)
		try {
			await chooseServer(address)
			setBusy(false)
			router.push("/start/browser")
		} catch (error) {
			setProblem(describeProblem(error))
			setBusy(false)
		}
	}

	return (
		<StepScreen
			message="The address only says which server to talk to. You still sign in with your account."
			primary={{
				busy,
				disabled: !address.trim(),
				label: busy ? "Looking for the Server" : "Connect",
				onPress: () => void connect(),
			}}
			symbol={{ name: "server", sf: "server.rack" }}
			title="Where is your server?"
		>
			<StepField
				autoFocus
				error={problem}
				onChangeText={setAddress}
				onSubmit={() => void connect()}
				placeholder="https://sync.example.com"
			/>
			<StepNote>
				{address.trim().startsWith("http://")
					? "Without https, use it only in a network that you trust."
					: "At home, use the address and the port, such as http://192.168.0.10:8080."}
			</StepNote>
		</StepScreen>
	)
}
