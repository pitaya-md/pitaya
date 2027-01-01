import { askVault, toCorePath } from "./coreVaults"

export interface CommentPart {
	text: string
	isMention: boolean
}

export interface CommentMessage {
	id: string
	/** `null` for what this device wrote without an account. */
	authorId: string | null
	createdAt: number
	parts: CommentPart[]
}

/** What people say about a part of a note. */
export interface CommentThread {
	id: string
	/** The text in the note. */
	quote: string
	isResolved: boolean
	messages: CommentMessage[]
}

/** A message that someone wants to hear of. */
export interface CommentNews {
	/** Relative to the vault. */
	note: string
	thread: string
	isMention: boolean
	message: CommentMessage
}

/** Someone that a comment can mention. */
export interface MentionedPerson {
	id: string
	name: string
}

/** From the oldest thread to the newest. */
export async function readComments(notePath: string): Promise<CommentThread[]> {
	const note = await toCorePath(notePath)
	return JSON.parse(await askVault(note, (core, vault) => core.noteComments(vault, note.path)))
}

export async function replyToComment(
	notePath: string,
	thread: string,
	author: string | null,
	text: string,
	people: readonly MentionedPerson[],
): Promise<CommentThread[]> {
	const note = await toCorePath(notePath)
	const names = JSON.stringify(people.map(({ id, name }) => ({ id, name })))
	return JSON.parse(
		await askVault(note, (core, vault) =>
			core.replyToComment(vault, note.path, thread, author, text, names),
		),
	)
}

export async function resolveComment(
	notePath: string,
	thread: string,
	author: string | null,
	isResolved: boolean,
): Promise<CommentThread[]> {
	const note = await toCorePath(notePath)
	return JSON.parse(
		await askVault(note, (core, vault) =>
			core.resolveComment(vault, note.path, thread, author, isResolved),
		),
	)
}

/** What the comments at a changed path say to a person since a time. */
export async function readCommentNews(
	changedPath: string,
	person: string,
	since: number,
): Promise<CommentNews[]> {
	const changed = await toCorePath(changedPath)
	return JSON.parse(
		await askVault(changed, (core, vault) => core.commentNews(vault, changed.path, person, since)),
	)
}

export async function isMentionedInNote(notePath: string, name: string): Promise<boolean> {
	const note = await toCorePath(notePath)
	return askVault(note, (core, vault) => core.noteMentions(vault, note.path, name))
}
