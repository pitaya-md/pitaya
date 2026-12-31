import { useState } from "react"

import { GlassMenu } from "@/components/ui/GlassMenu"
import { TextPromptDialog } from "@/components/ui/TextPromptDialog"
import {
	closeEntryMenu,
	useEntryMenu,
} from "@/features/file-explorer/entryMenuStore"
import {
	type ActiveTextPrompt,
	closeTextPrompt,
	submitTextPrompt,
	useTextPrompt,
} from "@/features/file-explorer/textPromptStore"

function PromptDialog({ prompt }: { prompt: ActiveTextPrompt }) {
	const [error, setError] = useState<string | null>(null)

	return (
		<TextPromptDialog
			confirmLabel={prompt.confirmLabel}
			error={error}
			initialValue={prompt.initialValue}
			message={prompt.message}
			onCancel={() => closeTextPrompt(prompt.id)}
			onChangeText={(value) =>
				setError(value.trim() ? (prompt.validate?.(value.trim()) ?? null) : null)
			}
			onConfirm={(value) => {
				void submitTextPrompt(prompt, value).then((submitError) => {
					if (submitError) setError(submitError)
					else closeTextPrompt(prompt.id)
				})
			}}
			placeholder={prompt.placeholder}
			title={prompt.title}
			visible
		/>
	)
}

export function FileExplorerHost() {
	const menu = useEntryMenu()
	const prompt = useTextPrompt()
	return (
		<>
			{menu ? (
				<GlassMenu
					anchor={{ height: 0, width: 0, x: menu.x, y: menu.y }}
					groups={menu.groups}
					header={menu.header}
					key={menu.id}
					onClose={closeEntryMenu}
				/>
			) : null}
			{prompt ? <PromptDialog key={prompt.id} prompt={prompt} /> : null}
		</>
	)
}
