import { requireNativeModule, requireNativeView, type SharedObject } from "expo"
import type { ComponentType, ReactNode, Ref } from "react"
import type { NativeSyntheticEvent, ViewProps } from "react-native"

/** `version` grows with each change, and `cursor` counts UTF-16 units from `start`. */
export interface FieldText {
	/** The whole note, with its frontmatter. */
	text: string
	/** Where the part begins that the field shows. */
	start: number
	version: number
	/** The last version that the person here made. The later ones come from others. */
	typedVersion: number
	cursor: number
	/** Without it only what the person here wrote goes to the file, which refuses it. */
	mayWrite: boolean
	/** Whether another device notes in the file who edited it and when. */
	leavesStamps: boolean
}

type FieldNoteEvents = {
	/** The file has to have the text of now, before another device looks after it. */
	saveWanted: (event: { number: number }) => void
	/** What the person wrote went to the history of the note, because they may not write it. */
	textSetAside: (event: { note: string }) => void
	/** The same, but the history did not take the text, which is nowhere else. */
	textUnkept: (event: { note: string; text: string }) => void
}

/**
 * The note that a field shows. The field goes away with its screen, and the text can still be read
 * here until `release`.
 */
declare class FieldNote extends SharedObject<FieldNoteEvents> {
	/** Answers once a field shows it. Before that nothing else works. */
	isShown(): Promise<void>
	/** Shows another note, as version 0. Events give its `name` back. */
	open(name: string, text: string): Promise<void>
	/** The open note has another `name` now. */
	rename(name: string): Promise<void>
	/**
	 * Lets the others in the vault write in the open note, whenever there is a connection. `id` and
	 * `name` are those of the account.
	 */
	share(vault: string, path: string, id: string, name: string): Promise<void>
	/** Lets the plugins of the vault change how the open note looks. */
	showPlugins(vault: string, path: string): Promise<void>
	/** With a `version`, closes only a note that is still that one, and returns whether it did. */
	close(version: number | null): Promise<boolean>
	/** Takes what others wrote and waits for a pause of the person here. */
	catchUp(): Promise<void>
	/** Answers `saveWanted`. */
	noteIsSaved(number: number): Promise<void>
	read(): Promise<FieldText | null>
	/**
	 * Takes a text that came from elsewhere. Returns its version, or `null` when the person typed
	 * after `version`.
	 */
	reload(text: string, version: number): Promise<number | null>
}

export type { FieldNote }

/** The commands are those that the core knows by name. */
export interface NoteFieldHandle {
	run(command: string): Promise<void>
	/** Folds or opens lines, also while nobody writes. */
	fold(command: string): Promise<void>
	/** The text that a command copies, or `null` when there is nothing for it at the cursor. */
	copied(command: string): Promise<string | null>
	/** Before the selected text, or over it with `replaces`. */
	insert(text: string, replaces: boolean): Promise<void>
	/** Puts one of the two in the place of what the last `onTyped` told. */
	choose(text: string | null, command: string | null): Promise<void>
	/** Opens the keyboard, or waits until the field is writable. */
	startWriting(): Promise<void>
	stopWriting(): Promise<void>
	/** Scrolls up to what stands above the text. */
	showTop(): Promise<void>
	/** Scrolls to a line of the note, from zero. */
	showLine(line: number): Promise<void>
	/** Counts as `cursor` of `FieldText`, and answers once the field has that much of the note. */
	putCursor(offset: number): Promise<void>
	/**
	 * Answers `onPictureWanted`. `location` is a path of the system, or `null` for a picture that is
	 * missing.
	 */
	showPicture(name: string, location: string | null): Promise<void>
	/** Fires `onPictureWanted` again for each picture that was missing. */
	wantMissingPictures(): Promise<void>
	/** Without `steps`, goes to the first match after the cursor. */
	find(query: string, steps: number | null): Promise<{ current: number; total: number }>
}

/** The keys of a real keyboard for a command, with Command or Control. */
export interface NoteShortcut {
	command: string
	label: string
	key: string
	withAlt: boolean
	withShift: boolean
}

/** The start of something that suggestions can finish. */
export interface TypedStart {
	kind: "command" | "link" | "tag"
	query: string
}

/** A link that leaves its note. */
export type NoteLink =
	| { kind: "web"; address: string }
	/** Another app opens it, so the person has to agree first. */
	| { kind: "app"; address: string }
	/** It could run something, so nothing opens it. */
	| { kind: "refused" }
	| { kind: "tag"; tag: string }
	/** For `followLink` of the core. React Native takes the name `target` in an event for the view. */
	| { kind: "file"; link: string; isWiki: boolean }

export interface NoteFieldProps extends ViewProps {
	/** Stands above the text and scrolls with it. It begins at the top and takes the whole width. */
	children?: ReactNode
	ref?: Ref<NoteFieldHandle>
	note: FieldNote
	/**
	 * `appearance` is that part of `app.json`. Only a community theme has the two files. They are never
	 * `null`, because Expo then refuses the whole theme on iPhone without a word.
	 */
	noteTheme: {
		appearance: string
		manifest?: string
		stylesheet?: string
		isDark: boolean
		/** Shows the Markdown as the file has it. */
		isSource: boolean
		/** The types of callouts that plugins declare, as JSON. */
		callouts: string
	}
	/** Without it the field takes neither the focus nor the keyboard. */
	isWritable: boolean
	/** Without it a tap on a task does nothing, also while nobody writes. */
	mayChange: boolean
	shortcuts: NoteShortcut[]
	/** How much of its end something else covers. */
	coveredBelow: number
	/** The height of `children`. */
	spaceAbove: number
	onScrolled: (event: NativeSyntheticEvent<{ offset: number }>) => void
	/** `isTyped` tells what the person here did from what others did. */
	onEdit: (event: NativeSyntheticEvent<{ isTyped: boolean }>) => void
	onLink: (event: NativeSyntheticEvent<NoteLink>) => void
	/** The note shows a picture that is not on the web. */
	onPictureWanted: (event: NativeSyntheticEvent<{ name: string }>) => void
	onCopyCode: (event: NativeSyntheticEvent<{ code: string }>) => void
	/** `location` is a file for the app to delete. */
	onPicturePasted: (
		event: NativeSyntheticEvent<{ note: string; location: string; mimeType: string }>,
	) => void
	/** Somebody waits for a part of a long note that a slow view does not have yet. */
	onFilling: (event: NativeSyntheticEvent<{ isWaiting: boolean }>) => void
	onShortcut: (event: NativeSyntheticEvent<{ command: string }>) => void
	/** Without fields when there is nothing to finish. */
	onTyped: (event: NativeSyntheticEvent<Partial<TypedStart>>) => void
	onWritingContext: (
		event: NativeSyntheticEvent<{ context: "text" | "list" | "selection" }>,
	) => void
}

/** The text view of the system over the core in Rust. */
export const NoteField: ComponentType<NoteFieldProps> = requireNativeView("PitayaNoteField")

export function createFieldNote(): FieldNote {
	const { FieldNote } = requireNativeModule<{ FieldNote: new () => FieldNote }>("PitayaNoteField")
	return new FieldNote()
}
