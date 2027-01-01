import type { AvatarTint } from "@/components/ui/Avatar"
import { getCurrentPerson, getMemberName, listNotePeople } from "@/features/collab/collabAdapter"
import type { CollabPerson } from "@/features/collab/collabTypes"

const MINUTE_MS = 60_000

export function formatCommentTime(timestamp: number, now = Date.now()): string {
	const minutes = Math.floor((now - timestamp) / MINUTE_MS)
	if (minutes <= 0) return "Just now"
	if (minutes < 60) return `${minutes} min ago`
	const hours = Math.floor(minutes / 60)
	if (hours < 24) return `${hours} h ago`
	return new Date(timestamp).toLocaleDateString("en-US", { month: "short", day: "numeric" })
}

export function authorOf(authorId: string | null): { name: string; tint: AvatarTint } {
	const you = getCurrentPerson()
	if (authorId === null || authorId === you.id) return { name: you.name, tint: you.tint }
	return { name: getMemberName(authorId), tint: "blue" }
}

export function listMentionCandidates(): CollabPerson[] {
	return listNotePeople().filter((person) => !person.isYou)
}
