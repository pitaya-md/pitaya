import { getErrorMessage } from "@pitaya/core"
import { File } from "expo-file-system"
import * as ImagePicker from "expo-image-picker"

import { toast } from "@/features/feedback/useToast"
import { extensionForMimeType, saveNoteImage, writeNoteImage } from "@/features/note/noteImageFiles"
import { workspaceChannel } from "@/features/workspace/workspaceChannel"

const MOBILE_INSERT_TEXT_COMMAND = "mobile.insert-text"

function extensionFor(asset: ImagePicker.ImagePickerAsset): string {
	const fromName = asset.fileName?.match(/\.[a-z0-9]+$/i)?.[0]
	return extensionForMimeType(asset.mimeType) ?? fromName?.toLowerCase() ?? ".png"
}

/** The person can open another note while the picture is saved. */
function insertInNote(filePath: string, markdown: string): void {
	if (workspaceChannel.getShownNote() === filePath) {
		workspaceChannel.sendCommand(MOBILE_INSERT_TEXT_COMMAND, markdown)
	} else {
		toast("The note closed before the image was ready. The image is in the vault.")
	}
}

/** Puts a picture that the person pasted into the note, and deletes the file that holds it. */
export async function insertPastedImage(
	filePath: string,
	location: string,
	mimeType: string,
): Promise<void> {
	const file = new File(location)
	try {
		const markdown = await saveNoteImage(filePath, await file.bytes(), mimeType)
		if (markdown) insertInNote(filePath, markdown)
	} catch (error) {
		toast(getErrorMessage(error))
	} finally {
		file.delete()
	}
}

export async function insertImageFromLibrary(filePath: string): Promise<void> {
	try {
		const result = await ImagePicker.launchImageLibraryAsync({
			allowsMultipleSelection: false,
			mediaTypes: ["images"],
			quality: 0.9,
		})
		const asset = result.canceled ? null : result.assets[0]
		if (!asset) return
		const markdown = await writeNoteImage(
			filePath,
			await new File(asset.uri).bytes(),
			extensionFor(asset),
		)
		if (markdown) insertInNote(filePath, markdown)
	} catch (error) {
		toast(getErrorMessage(error))
	}
}
