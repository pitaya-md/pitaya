import type { SharedNoteBundle } from "@pitaya/platform"
import { getPlatform } from "@pitaya/platform"
import { getBaseName, joinPath, splitExtension } from "@pitaya/platform/utils"
import { getVaultIndex, trackCreatedFiles } from "../stores/vaultStore"
import { rewriteAttachmentLinks } from "./sharedNote"

function reserveUniquePath(folder: string, name: string, taken: Set<string>): string {
	const { baseName, extension } = splitExtension(name)
	let path = joinPath(folder, name)
	for (let number = 2; taken.has(path); number += 1) {
		path = joinPath(folder, `${baseName} ${number}${extension}`)
	}
	taken.add(path)
	return path
}

export function fromBase64(data: string): Uint8Array {
	return Uint8Array.from(atob(data), (char) => char.charCodeAt(0))
}

export async function saveSharedNoteCopy(
	bundle: SharedNoteBundle,
	vaultPath: string,
	toPortableName: (title: string) => string,
): Promise<string> {
	const fs = getPlatform().fs
	const existing = new Set(
		getVaultIndex()
			.getFiles()
			.map((file) => file.path),
	)
	const stem = bundle.title.trim() ? toPortableName(bundle.title) : "Shared note"
	const notePath = reserveUniquePath(vaultPath, `${stem}.md`, existing)
	const assetsFolder = `${getBaseName(notePath).replace(/\.md$/, "")} files`
	if (bundle.attachments.length > 0) await fs.createDir(joinPath(vaultPath, assetsFolder))
	const names = new Set<string>()
	const relativePaths = await Promise.all(
		bundle.attachments.map(async (attachment) => {
			const assetPath = reserveUniquePath(
				joinPath(vaultPath, assetsFolder),
				toPortableName(getBaseName(attachment.path)),
				names,
			)
			await fs.writeBinaryFile(assetPath, fromBase64(attachment.data))
			return `${assetsFolder}/${getBaseName(assetPath)}`
		}),
	)
	await fs.writeFile(
		notePath,
		rewriteAttachmentLinks(bundle, (index) => relativePaths[index] ?? ""),
	)
	trackCreatedFiles(
		[notePath, ...relativePaths.flatMap((path) => (path ? [joinPath(vaultPath, path)] : []))],
		bundle.attachments.length > 0 ? [joinPath(vaultPath, assetsFolder)] : [],
	)
	return notePath
}
