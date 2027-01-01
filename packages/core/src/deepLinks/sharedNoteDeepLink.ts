export interface SharedNoteDeepLink {
	shareId: string
	key: string
}

export function parseSharedNoteDeepLink(value: string): SharedNoteDeepLink | null {
	try {
		const url = new URL(value)
		if (url.protocol !== "pitaya:" || url.hostname !== "s") return null
		const shareId = decodeURIComponent(url.pathname.replace(/^\/+/, ""))
		const key = new URLSearchParams(url.hash.replace(/^#/, "")).get("k")
		return shareId && key ? { shareId, key } : null
	} catch {
		return null
	}
}
