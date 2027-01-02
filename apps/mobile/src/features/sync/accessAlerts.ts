import { showToast } from "@/features/feedback/toastStore"
import { openVersionHistory } from "@/features/navigation/routes"
import { canEditNote } from "@/features/note/noteAccess"
import { noteCache } from "@/notes/noteCache"
import { getPlatform } from "@/platform"
import { useVaultStore } from "@/stores/vaultStore"
import { getNoteTitle, joinPath, VAULT_CONFIG_DIR } from "@/utils/paths"

/** Long enough for somebody who just came back to the app. */
const SHOWN_MS = 15_000
/** Sync tells about one file at a time. */
const TOGETHER_MS = 1000

function tellUndone([first, ...others]: readonly string[]): void {
	if (!first) return
	if (others.length > 0) {
		const notes = `${others.length + 1} notes that you changed`
		const reason = canEditNote(first)
			? `Others also changed ${notes}.`
			: `You can only view ${notes}.`
		showToast(`${reason} What you wrote is in their version history.`, { duration: SHOWN_MS })
		return
	}
	const note = `“${getNoteTitle(first)}”`
	const reason = canEditNote(first)
		? `Others changed ${note} while you were not connected.`
		: `You can only view ${note}.`
	showToast(`${reason} What you wrote is in its version history.`, {
		action: { label: "Show", onPress: () => openVersionHistory(first) },
		duration: SHOWN_MS,
	})
}

function tellLost(paths: readonly string[]): void {
	const [first] = paths
	if (!first) return
	const files = paths.length === 1 ? `“${getNoteTitle(first)}”` : `${paths.length} files`
	showToast(`You no longer have access to ${files}`, { duration: SHOWN_MS })
}

/** Gathers paths for a moment, to tell of them at once. */
function gather(tell: (paths: readonly string[]) => void) {
	const paths = new Set<string>()
	let timer: ReturnType<typeof setTimeout> | null = null
	const stop = () => {
		if (timer) clearTimeout(timer)
		timer = null
	}
	return {
		add(path: string) {
			paths.add(path)
			stop()
			timer = setTimeout(() => {
				tell([...paths])
				paths.clear()
			}, TOGETHER_MS)
		},
		stop,
	}
}

/** Tells a person whose access to notes became smaller where the text is that they wrote there. */
export function startAccessAlerts(): () => void {
	const undone = gather(tellUndone)
	const lost = gather(tellLost)
	const unsubscribes = [
		noteCache.onTextSetAside(undone.add),
		getPlatform().sync.onActivity(({ kind, path }) => {
			const vaultPath = useVaultStore.getState().vault?.path
			if (!vaultPath || path.startsWith(`${VAULT_CONFIG_DIR}/`)) return
			if (kind === "restored") undone.add(joinPath(vaultPath, path))
			if (kind === "lost") lost.add(joinPath(vaultPath, path))
		}),
		undone.stop,
		lost.stop,
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}
