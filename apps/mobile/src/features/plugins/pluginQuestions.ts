import { openMobileNote } from "@/bootstrap/appCommands"
import { noteEditors } from "@/features/editor/noteEditors"
import { addModal } from "@/features/plugins/pluginsStore"
import { extractFrontmatterBody } from "@/notes/frontmatter"
import { noteCache } from "@/notes/noteCache"
import { getPlatform } from "@/platform"
import { answerPlugin } from "@/platform/plugins"
import { flushPendingWrites } from "@/runtime/appStartup"
import { useEditorStore } from "@/stores/editorStore"
import { useVaultStore } from "@/stores/vaultStore"
import { joinPath, toVaultRelativePath } from "@/utils/paths"

import type { PluginEvent, PluginQuestions } from "../../../modules/pitaya-core"

type Answers = {
	[What in keyof PluginQuestions]: (
		details: PluginQuestions[What]["details"],
	) => Promise<PluginQuestions[What]["answer"]>
}

type Asked = Extract<PluginEvent, { type: "asked" }>

let nextText = 1

function getVaultPath(): string {
	const vaultPath = useVaultStore.getState().vault?.path
	if (!vaultPath) throw new Error("No vault is open")
	return vaultPath
}

const answers: Answers = {
	async note() {
		await noteEditors.flush()
		const { activeFilePath, cursor } = useEditorStore.getState()
		const note = activeFilePath ? noteCache.getEntry(activeFilePath) : undefined
		const path = activeFilePath ? toVaultRelativePath(activeFilePath, getVaultPath()) : null
		if (!note || !path) return null
		const text = extractFrontmatterBody(note.content)
		const at = Math.min(cursor?.offset ?? 0, text.length)
		return { from: at, path, text, to: at }
	},
	async insertText({ replaces, text }) {
		if (!noteEditors.getPath()) throw new Error("No note is open")
		noteEditors.run(replaces ? "mobile.replace-selection" : "mobile.insert-text", text)
		return null
	},
	async saveNotes() {
		await noteEditors.flush()
		await flushPendingWrites()
		return null
	},
	async openFile({ path }) {
		openMobileNote(joinPath(getVaultPath(), path))
		return null
	},
	async openMarkdown({ content, title }) {
		addModal({ content, id: `text-${nextText++}`, kind: "text", title })
		return null
	},
	readClipboard: () => getPlatform().clipboard.readText(),
	async writeClipboard({ text }) {
		await getPlatform().clipboard.writeText(text)
		return null
	},
	async openExternal({ url }) {
		await getPlatform().app.openExternalUrl(url)
		return null
	},
	notificationPermission: () => getPlatform().notifications.getPermission(),
	async notify({ body, details, plugin, title }) {
		const { id, silent } = details as { id?: unknown; silent?: unknown }
		const { delivered, reason } = await getPlatform().notifications.send({
			body: body ?? undefined,
			id: typeof id === "string" ? `${plugin}:${id}` : undefined,
			pluginId: plugin,
			silent: silent === true,
			source: "plugin",
			title,
		})
		if (!delivered) throw new Error(reason ?? "The system did not show the notification")
		return null
	},
}

/** A plugin finds in the files and the note what the person typed a moment ago. */
export async function answerQuestion({ details, id, what }: Asked): Promise<void> {
	try {
		const answer = answers[what] as (details: Asked["details"]) => Promise<unknown>
		await answerPlugin(id, await answer(details), null)
	} catch (error) {
		await answerPlugin(id, null, error instanceof Error ? error.message : String(error))
	}
}
