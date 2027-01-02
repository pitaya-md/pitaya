import { Alert, Linking } from "react-native"

import { toast } from "@/features/feedback/useToast"
import { openNote, openPdf, openTagPage } from "@/features/navigation/routes"
import { getPlatform } from "@/platform"
import { findLinkEnd } from "@/platform/noteIndex"
import { useVaultStore } from "@/stores/vaultStore"
import {
	getBaseName,
	getParentPath,
	isMarkdownPath,
	isPdfPath,
	stripMarkdownExtension,
} from "@/utils/paths"
import { getErrorMessage } from "@/utils/reportAppError"

import type { NoteLink } from "../../../modules/pitaya-core/noteField"

function ask(title: string, message: string, agree: string): Promise<boolean> {
	return new Promise((resolve) => {
		Alert.alert(
			title,
			message,
			[
				{ onPress: () => resolve(false), style: "cancel", text: "Cancel" },
				{ onPress: () => resolve(true), text: agree },
			],
			{ cancelable: true, onDismiss: () => resolve(false) },
		)
	})
}

async function openInOtherApp(address: string): Promise<void> {
	if (!(await ask("Open this link in another app?", address, "Open"))) return
	await Linking.openURL(address).catch(() => toast("No app on this device opens this link"))
}

async function offerNote(path: string): Promise<void> {
	const title = stripMarkdownExtension(getBaseName(path))
	const question = `Create “${title}”?`
	if (!(await ask(question, "There is no note with this name yet.", "Create Note"))) return
	const { createFileWithContent } = useVaultStore.getState()
	openNote(await createFileWithContent(getParentPath(path), getBaseName(path), ""), {
		keepsBelow: true,
	})
}

/** `showLine` is for a link that names a heading or block of the note at `path`. */
async function openFile(
	note: string,
	{ isWiki, link }: Extract<NoteLink, { kind: "file" }>,
	showLine: (path: string, line: number) => void,
): Promise<void> {
	const { isMissing, line, path } = await findLinkEnd(note, link, isWiki)
	if (path === null) return toast(`“${link}” is not in the vault`)
	if (isMissing) return offerNote(path)
	if (isPdfPath(path)) return openPdf(path)
	if (!isMarkdownPath(path)) return toast(`“${getBaseName(path)}” does not open on the phone yet`)
	if (line !== null) showLine(path, line)
	openNote(path, { keepsBelow: true })
}

async function open(
	note: string,
	link: NoteLink,
	showLine: (path: string, line: number) => void,
): Promise<void> {
	switch (link.kind) {
		case "web":
			return getPlatform().app.openExternalUrl(link.address)
		case "app":
			return openInOtherApp(link.address)
		case "refused":
			return toast("This link was not opened. It leads to a file outside the vault or to a script.")
		case "tag":
			return openTagPage(link.tag)
		case "file":
			return openFile(note, link, showLine)
	}
}

/** Follows a link of the note at `note`. */
export function followNoteLink(
	note: string,
	link: NoteLink,
	showLine: (path: string, line: number) => void,
): void {
	open(note, link, showLine).catch((error: unknown) => toast(getErrorMessage(error)))
}
