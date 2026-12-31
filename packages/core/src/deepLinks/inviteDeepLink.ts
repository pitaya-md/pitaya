export interface InviteDeepLink {
	token: string
	linkKey: string | null
}

export function parseInviteDeepLink(value: string): InviteDeepLink | null {
	try {
		const url = new URL(value)
		if (url.protocol !== "pitaya:" || url.hostname !== "invite") return null
		const token = decodeURIComponent(url.pathname.replace(/^\/+/, ""))
		if (!token) return null
		const linkKey = new URLSearchParams(url.hash.replace(/^#/, "")).get("k")
		return { token, linkKey }
	} catch {
		return null
	}
}
