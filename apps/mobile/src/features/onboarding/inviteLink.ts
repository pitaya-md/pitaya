export interface PastedInvite {
	linkKey: string | null
	server: string | null
	token: string
}

/** A pasted invitation: `https://server/invite/token#k=…` or `pitaya://invite/token#k=…`. */
export function parsePastedInvite(text: string): PastedInvite | null {
	const trimmed = text.trim()
	try {
		const url = new URL(trimmed)
		if (url.protocol === "pitaya:" && url.hostname === "invite") {
			const token = decodeURIComponent(url.pathname.replace(/^\/+/u, ""))
			if (!token || token.includes("/")) return null
			return {
				linkKey: new URLSearchParams(url.hash.replace(/^#/u, "")).get("k"),
				server: url.searchParams.get("server"),
				token,
			}
		}
		if (url.protocol !== "https:" && url.protocol !== "http:") return null
		const path = url.pathname
		const cut = path.lastIndexOf("/invite/")
		if (cut < 0) return null
		const token = decodeURIComponent(path.slice(cut + "/invite/".length))
		if (!token || token.includes("/")) return null
		const serverPath = path.slice(0, cut)
		return {
			linkKey: new URLSearchParams(url.hash.replace(/^#/u, "")).get("k"),
			server: `${url.origin}${serverPath}`,
			token,
		}
	} catch {
		return null
	}
}
