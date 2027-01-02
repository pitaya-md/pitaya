import { getMemberName } from "@/features/collab/collabAdapter"
import { getCommentAuthor, refreshComments } from "@/features/comments/commentsStore"
import { openNote, presentSheet } from "@/features/navigation/routes"
import { getPlatform, type NotificationActivation } from "@/platform"
import { type CommentNews, isMentionedInNote, readCommentNews } from "@/platform/comments"
import type { TasksSettings } from "@/platform/settings"
import { getSettings } from "@/platform/settingsState"
import { useAuthStore } from "@/stores/authStore"
import { useVaultStore } from "@/stores/vaultStore"
import { changesFileHere } from "@/sync/activity"
import { getNoteTitle, isMarkdownPath, joinPath, VAULT_FILES } from "@/utils/paths"

const NOTIFICATION_KIND = "comment"
const PREVIEW_LENGTH = 140

/** Times such as `22:00` sort like the hours of a day. */
function isQuiet({ quietHoursStart: start, quietHoursEnd: end }: TasksSettings): boolean {
	const now = new Date()
	const pad = (value: number) => String(value).padStart(2, "0")
	const time = `${pad(now.getHours())}:${pad(now.getMinutes())}`
	return start <= end ? time >= start && time < end : time >= start || time < end
}

function notify(message: {
	id: string
	note: string
	thread: string | null
	title: string
	body: string
}): void {
	const { notifications } = getPlatform()
	const settings = getSettings().tasks
	const vaultPath = useVaultStore.getState().vault?.path
	const isWanted = settings.mentionsEnabled && !(settings.quietHoursEnabled && isQuiet(settings))
	if (!vaultPath || !isWanted || !notifications.getCapabilities().supported) return
	const { body, id, note, thread, title } = message
	notifications
		.send({
			activationScope: vaultPath,
			body,
			id,
			metadata: { kind: NOTIFICATION_KIND, note, thread },
			silent: !settings.sound,
			source: "core",
			tag: thread ?? note,
			title,
		})
		.catch((error) => console.warn("[comments] a notification was not sent:", error))
}

function preview({ message }: CommentNews): string {
	const text = message.parts.map((part) => (part.isMention ? `@${part.text}` : part.text)).join("")
	const line = text.replace(/\s+/g, " ").trim()
	return line.length > PREVIEW_LENGTH ? `${line.slice(0, PREVIEW_LENGTH - 1)}…` : line
}

function open({ payload, scope }: NotificationActivation): void {
	const { note, thread } = payload ?? {}
	if (typeof note !== "string") return
	const notePath = joinPath(scope, note)
	openNote(notePath)
	if (typeof thread === "string") presentSheet("comments", { filePath: notePath })
}

/** Tells about answers and mentions that sync brings while the app is open. */
export function startComments(): () => void {
	const startedAt = Date.now()
	const told = new Set<string>()
	const mentions = new Map<string, boolean>()
	let opened: NotificationActivation | null = null

	const readNews = async (vaultPath: string, path: string) => {
		const note = path.slice(VAULT_FILES.comments.length + 1).replace(/\.json$/, "")
		await refreshComments(joinPath(vaultPath, note))
		const author = getCommentAuthor()
		if (!author) return
		for (const news of await readCommentNews(joinPath(vaultPath, path), author, startedAt)) {
			if (told.has(news.message.id)) continue
			told.add(news.message.id)
			const name = getMemberName(news.message.authorId)
			notify({
				body: `“${preview(news)}” in ${getNoteTitle(news.note)}`,
				id: `comment-${news.message.id}`,
				note: news.note,
				thread: news.thread,
				title: news.isMention ? `${name} mentioned you` : `${name} replied`,
			})
		}
	}

	const readNote = async (vaultPath: string, path: string) => {
		const user = useAuthStore.getState().user
		const name = user?.displayName || user?.email
		if (!name) return
		const notePath = joinPath(vaultPath, path)
		const isMentioned = await isMentionedInNote(notePath, name)
		const metadata = mentions.has(notePath)
			? null
			: await getPlatform().fs.getFileMetadata(notePath)
		const isNew = metadata !== null && metadata.createdAt >= startedAt
		const wasMentioned = mentions.get(notePath) ?? !isNew
		mentions.set(notePath, isMentioned)
		if (!isMentioned || wasMentioned) return
		notify({
			body: `in ${getNoteTitle(path)}`,
			id: `mention-${notePath}-${Date.now()}`,
			note: path,
			thread: null,
			title: "You were mentioned",
		})
	}

	/** The app can start with a notification, before its vault is open. */
	const openWaiting = () => {
		if (!opened || opened.scope !== useVaultStore.getState().vault?.path) return
		open(opened)
		opened = null
	}

	const unsubscribes = [
		getPlatform().sync.onActivity((activity) => {
			const vaultPath = useVaultStore.getState().vault?.path
			if (!vaultPath || !changesFileHere(activity)) return
			const { path } = activity
			const isComments = path.startsWith(`${VAULT_FILES.comments}/`)
			if (!isComments && !isMarkdownPath(path)) return
			const read = isComments ? readNews(vaultPath, path) : readNote(vaultPath, path)
			read.catch((error) => console.warn("[comments] a change was not read:", error))
		}),
		useVaultStore.subscribe((state, previous) => {
			if (state.vault?.path !== previous.vault?.path) openWaiting()
		}),
		getPlatform().notifications.onActivation?.((activation) => {
			if (activation.payload?.kind !== NOTIFICATION_KIND) return
			opened = activation
			openWaiting()
		}),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe?.()
	}
}
