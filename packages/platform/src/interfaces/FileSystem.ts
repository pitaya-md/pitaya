export interface FileEntry {
	path: string
	name: string
	isDir: boolean
	size?: number
	mtime?: number
}

export interface FileMetadata {
	createdAt: number
	modifiedAt: number
}

export interface TextFileRead {
	content: string
	modifiedAt: number
	size: number
}

export interface FileSnapshot {
	content: string
	hash: string
	metadata: FileMetadata
}

export interface WatchEvent {
	path: string
	kind: "created" | "modified" | "deleted" | "renamed"
	watcherId?: string
	entry?: FileEntry
}

export interface WatchOptions {
	includeHidden?: boolean
	followSymlinks?: boolean
}

/** Why a note got another text. */
export type NoteVersionReason = "edit" | "external" | "restore"

export interface NoteVersion {
	id: string
	timestamp: number
	reason: NoteVersionReason
	size: number
	hash: string
}

/** The earlier texts of the notes of a vault, where the platform keeps what each write replaces. */
export interface NoteHistory {
	list(path: string): Promise<NoteVersion[]>
	read(path: string, id: string): Promise<string>
	/** For a text that no write replaces, because it is not on the disk. */
	keep(path: string, content: string, reason: NoteVersionReason): Promise<void>
}

export interface FileSystem {
	/** `null` where the app itself has to keep the earlier texts. */
	getNoteHistory?(vaultPath: string): Promise<NoteHistory | null>
	readFile(path: string): Promise<string>
	readFileSnapshot(path: string): Promise<FileSnapshot>
	readTextFiles(paths: readonly string[]): Promise<(TextFileRead | null)[]>
	readBinaryFile?(path: string): Promise<Uint8Array>
	writeFileSnapshot?(path: string, content: string): Promise<FileSnapshot>
	/** One text with what was typed over `base` and what something else made of `base` meanwhile. */
	joinTypedText?(base: string, typed: string, current: string): Promise<string>
	writeFile(path: string, content: string): Promise<void>
	atomicWriteFile(path: string, content: string): Promise<void>
	/** Writes a text made from `base`. Returns `false`, without writing, when the file has another one.
	 * A file that is missing is made when `base` is empty. */
	editFile(path: string, base: string, content: string): Promise<boolean>
	writeBinaryFile(path: string, data: Uint8Array): Promise<void>
	copyFile?(sourcePath: string, targetPath: string): Promise<void>
	deleteFile(path: string): Promise<void>
	renameFile(oldPath: string, newPath: string): Promise<void>
	createDir(path: string): Promise<void>
	listDir(path: string): Promise<FileEntry[]>
	hashFile(path: string): Promise<string>
	getFileMetadata(path: string): Promise<FileMetadata>
	startWatching(
		path: string,
		callback: (event: WatchEvent) => void,
		options?: WatchOptions,
	): Promise<() => void>
	downloadFile(url: string, destPath: string): Promise<void>
	downloadAndExtract(url: string, destDir: string): Promise<void>
}
