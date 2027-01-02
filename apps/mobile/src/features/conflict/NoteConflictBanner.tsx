import { useState } from "react"

import { resolveConflictByPath } from "@/features/conflict/conflictAdapter"
import { ConflictBannerView } from "@/features/conflict/ConflictBannerView"
import { toast } from "@/features/feedback/useToast"
import { openConflict } from "@/features/navigation/routes"
import { useSyncStore } from "@/stores/syncStore"
import { toVaultRelativePath } from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"

async function keepVersion(
	filePath: string,
	vaultPath: string | undefined,
	choice: "local" | "remote",
): Promise<void> {
	try {
		await resolveConflictByPath(filePath, vaultPath, choice)
		toast(choice === "local" ? "Kept your version" : "Kept the other device's version")
	} catch (error) {
		toast(getErrorMessage(error))
	}
}

export function NoteConflictBanner({
	filePath,
	vaultPath,
}: {
	filePath: string | null
	vaultPath: string | undefined
}) {
	const [busy, setBusy] = useState(false)
	const relativePath = filePath && vaultPath ? toVaultRelativePath(filePath, vaultPath) : null
	const conflicted = useSyncStore((state) =>
		relativePath ? state.conflicts.includes(relativePath) : false,
	)
	if (!conflicted || !filePath) return null

	const keep = (choice: "local" | "remote") => {
		setBusy(true)
		void keepVersion(filePath, vaultPath, choice).then(() => setBusy(false))
	}

	return (
		<ConflictBannerView
			busy={busy}
			onCompare={() => openConflict(filePath)}
			onKeepMine={() => keep("local")}
			onKeepTheirs={() => keep("remote")}
		/>
	)
}
