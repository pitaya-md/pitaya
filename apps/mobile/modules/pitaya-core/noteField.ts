import { requireNativeView } from "expo"
import type { ComponentType, Ref } from "react"
import type { NativeSyntheticEvent, ViewProps } from "react-native"

/** What the person wrote. `version` grows with each change, and `cursor` counts UTF-16 units. */
export interface FieldText {
	text: string
	version: number
	cursor: number
}

/** The commands are those that the core knows by name. */
export interface NoteFieldHandle {
	/** Shows another note, as version 0. Events give its `name` back. */
	open(name: string, text: string): Promise<void>
	close(): Promise<void>
	read(): Promise<FieldText | null>
	/**
	 * Takes a text that came from elsewhere. Returns its version, or `null` when the person typed
	 * after `version`.
	 */
	reload(text: string, version: number): Promise<number | null>
	run(command: string): Promise<void>
	insert(text: string): Promise<void>
	/** Puts one of the two in the place of what the last `onTyped` told. */
	choose(text: string | null, command: string | null): Promise<void>
	/** Opens the keyboard, or waits until the field is writable. */
	startWriting(): Promise<void>
	stopWriting(): Promise<void>
	/** Scrolls to a line of the note, from zero. */
	showLine(line: number): Promise<void>
	/**
	 * Answers `onPictureWanted`. `location` is a path of the system, or `null` for a picture that is
	 * missing.
	 */
	showPicture(name: string, location: string | null): Promise<void>
	/** Without `steps`, goes to the first match after the cursor. */
	find(query: string, steps: number | null): Promise<{ current: number; total: number }>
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
	ref?: Ref<NoteFieldHandle>
	/** `appearance` is that part of `app.json`. A community theme also has its two files. */
	noteTheme: {
		appearance: string
		manifest: string | null
		stylesheet: string | null
		isDark: boolean
	}
	/** Without it the field takes neither the focus nor the keyboard. */
	isWritable: boolean
	/** How much of its end something else covers. */
	coveredBelow: number
	onEdit: () => void
	onLink: (event: NativeSyntheticEvent<NoteLink>) => void
	/** The note shows a picture that is not on the web. */
	onPictureWanted: (event: NativeSyntheticEvent<{ name: string }>) => void
	onCopyCode: (event: NativeSyntheticEvent<{ code: string }>) => void
	/** `location` is a file for the app to delete. */
	onPicturePasted: (
		event: NativeSyntheticEvent<{ note: string; location: string; mimeType: string }>,
	) => void
	/** Without fields when there is nothing to finish. */
	onTyped: (event: NativeSyntheticEvent<Partial<TypedStart>>) => void
	onWritingContext: (
		event: NativeSyntheticEvent<{ context: "text" | "list" | "selection" }>,
	) => void
}

/** The text view of the system over the core in Rust. */
export const NoteField: ComponentType<NoteFieldProps> = requireNativeView("PitayaNoteField")
