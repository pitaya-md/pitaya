import { parseInviteDeepLink } from "@/deepLinks/inviteDeepLink"
import { parseSharedNoteDeepLink } from "@/deepLinks/sharedNoteDeepLink"
import { parseTemplateDeepLink } from "@/deepLinks/templateDeepLink"
import { sharedItemArrived } from "@/features/capture/sharedItems"

function query(params: Record<string, string | null>): string {
	const search = new URLSearchParams()
	for (const [key, value] of Object.entries(params)) if (value) search.set(key, value)
	return search.toString()
}

/** The page of the server comes back with this link, and `signIn` takes it. It goes into no log. */
const SIGN_IN_LINK = "pitaya://sign-in?"

/** What was shared is on the disk already, and waits there for a vault. */
const SAVE_SHARED_LINK = "pitaya://save-shared"

export function redirectSystemPath({
	initial,
	path,
}: {
	path: string
	initial: boolean
}): string | null {
	if (path.startsWith(SIGN_IN_LINK)) return initial ? "/" : null
	if (path === SAVE_SHARED_LINK) {
		sharedItemArrived()
		return initial ? "/" : null
	}
	const sharedNote = parseSharedNoteDeepLink(path)
	if (sharedNote)
		return `/shared-note?${query({ shareId: sharedNote.shareId, key: sharedNote.key })}`
	const invite = parseInviteDeepLink(path)
	if (invite) return `/invite?${query({ token: invite.token, linkKey: invite.linkKey })}`
	const templateSlug = parseTemplateDeepLink(path)
	if (templateSlug) return `/public-template?${query({ slug: templateSlug })}`
	return path
}
