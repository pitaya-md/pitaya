import { parseInviteDeepLink, parseSharedNoteDeepLink, parseTemplateDeepLink } from "@pitaya/core"

function query(params: Record<string, string | null>): string {
	const search = new URLSearchParams()
	for (const [key, value] of Object.entries(params)) if (value) search.set(key, value)
	return search.toString()
}

/** The page of the server comes back with this link, and `signIn` takes it. It goes into no log. */
const SIGN_IN_LINK = "pitaya://sign-in?"

export function redirectSystemPath({
	initial,
	path,
}: {
	path: string
	initial: boolean
}): string | null {
	if (path.startsWith(SIGN_IN_LINK)) return initial ? "/" : null
	const sharedNote = parseSharedNoteDeepLink(path)
	if (sharedNote)
		return `/shared-note?${query({ shareId: sharedNote.shareId, key: sharedNote.key })}`
	const invite = parseInviteDeepLink(path)
	if (invite) return `/invite?${query({ token: invite.token, linkKey: invite.linkKey })}`
	const templateSlug = parseTemplateDeepLink(path)
	if (templateSlug) return `/public-template?${query({ slug: templateSlug })}`
	return path
}
