/** A note that everyone with its link can read. */
export interface NoteShareInfo {
	id: string
	vaultId: string
	filePath: string
	/** `null` when this app cannot make it. */
	link: string | null
}

export interface SharedNoteAttachment {
	path: string
	type: string
	data: string
}

export interface SharedNoteBundle {
	v: 1
	title: string
	markdown: string
	html: string
	attachments: SharedNoteAttachment[]
	author?: string | null
	tags?: string[]
}

export interface Shares {
	list(vaultId: string): Promise<NoteShareInfo[]>
	publish(vaultId: string, filePath: string, bundle: SharedNoteBundle): Promise<NoteShareInfo>
	/** Rejects when somebody stopped sharing the note meanwhile. */
	publishAgain(share: NoteShareInfo, bundle: SharedNoteBundle): Promise<NoteShareInfo>
	revoke(vaultId: string, shareId: string): Promise<void>
	open(shareId: string, key: string): Promise<SharedNoteBundle>
}
