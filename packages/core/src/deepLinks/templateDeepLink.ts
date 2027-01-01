export function parseTemplateDeepLink(value: string): string | null {
	try {
		const url = new URL(value)
		if (url.protocol !== "pitaya:" || url.hostname !== "t") return null
		const slug = decodeURIComponent(url.pathname.replace(/^\/+/, ""))
		return /^[A-Za-z0-9_-]{4,64}$/.test(slug) ? slug : null
	} catch {
		return null
	}
}
