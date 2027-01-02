import type { SharedFile, SharedItem } from "@/features/capture/sharedItems"

const LONGEST_TITLE = 80

function asLink(text: string): URL | null {
	if (/\s/u.test(text)) return null
	try {
		const url = new URL(text)
		return url.protocol === "https:" || url.protocol === "http:" ? url : null
	} catch {
		return null
	}
}

const inLabel = (text: string) => text.replace(/\s+/gu, " ").replace(/[\\[\]]/gu, "\\$&")
const inAddress = (address: string) =>
	address.replace(/[()<>\s]/gu, (found) =>
		found === "(" ? "%28" : found === ")" ? "%29" : encodeURIComponent(found),
	)

export const isImage = (file: SharedFile) => file.type.startsWith("image/")
const isNote = (file: SharedFile) => /\.(md|markdown|txt)$/iu.test(file.name)

/** Files that are notes already, so a new note of them is a copy. */
export function bringsNotes({ files, text }: SharedItem): boolean {
	return text.trim() === "" && files.length > 0 && files.every(isNote)
}

/** The name that a file with text has as a note. */
export const asNoteName = (name: string) => name.replace(/\.(md|markdown|txt)$/iu, ".md")

/** What the person wrote or the other app sent, as Markdown. */
export function sharedText({ text, title }: SharedItem): string {
	const trimmed = text.replace(/\r\n?/gu, "\n").trim()
	const link = asLink(trimmed)
	if (!link) return trimmed
	return `[${inLabel(title.trim() || link.host)}](${inAddress(trimmed)})`
}

/** `address` is relative to the note. */
export function fileLink(file: SharedFile, name: string, address: string): string {
	const target = inAddress(encodeURI(address).replace(/[?#]/gu, encodeURIComponent))
	return `${isImage(file) ? "!" : ""}[${inLabel(name)}](${target})`
}

export function sharedTitle({ files, text, title }: SharedItem): string {
	const trimmed = text.trim()
	const link = asLink(trimmed)
	const firstLine = trimmed.split("\n", 1)[0].replace(/^#+\s+/u, "")
	const fileName = files[0]?.name.replace(/\.[^.]+$/u, "")
	const name = title.trim() || (link ? link.host : firstLine) || fileName || "Shared note"
	const characters = Array.from(name)
	if (characters.length <= LONGEST_TITLE) return name
	return characters.slice(0, LONGEST_TITLE).join("").replace(/\s+\S*$/u, "")
}

/** Adds to the end, with one empty line in between. */
export function withShared(content: string, added: string): string {
	const before = content.trimEnd()
	if (before === "") return `${added}\n`
	return `${before}\n\n${added}\n`
}
