import { isUnsupported } from "../client"
import type { App } from "./app"
import { frontmatterText, getFrontMatterInfo, parseYaml, stringifyYaml } from "./frontmatter"
import { joinPath, normalizePath, parentPath, splitExtension } from "./paths"
import { ConfirmationModal } from "./popups"
import type { TAbstractFile, TFile, TFolder } from "./vault"
import type { WorkspaceLeaf } from "./workspace"

interface NewNoteOptions {
	sourcePath?: string
	parent?: TFolder
	name?: string
}

export class FileManager {
	readonly app: App

	constructor(app: App) {
		this.app = app
	}

	getNewFileParent(sourcePath: string, _newFilePath?: string): TFolder {
		const { vault } = this.app
		return (sourcePath && vault.getFileByPath(sourcePath)?.parent) || vault.getRoot()
	}

	async createNewNote({ sourcePath = "", parent, name }: NewNoteOptions = {}): Promise<TFile> {
		const folder = parent ?? this.getNewFileParent(sourcePath)
		return this.createNewMarkdownFile(folder, name)
	}

	/** Undocumented. */
	createNewMarkdownFile(parent?: TFolder | null, name?: string, content = ""): Promise<TFile> {
		return this.createNewFile(parent, name, "md", content)
	}

	/** Undocumented. Plugins name the folder by its object or its path. */
	async createNewFile(
		parent?: TFolder | string | null,
		name = "Untitled",
		extension = "md",
		content = "",
	): Promise<TFile> {
		const { vault } = this.app
		const folder = typeof parent === "string" ? parent : (parent ?? vault.getRoot()).path
		return vault.create(vault.getAvailablePath(joinPath(folder, name), extension), content)
	}

	/** Undocumented. */
	async createAndOpenMarkdownFile(name?: string, leaf?: WorkspaceLeaf): Promise<TFile> {
		const parent = this.getNewFileParent(this.app.workspace.getActiveFile()?.path ?? "")
		const file = await this.createNewMarkdownFile(parent, name)
		await (leaf ?? this.app.workspace.getLeaf(false)).openFile(file)
		return file
	}

	/** Undocumented older name that plugins still call. */
	promptForFileDeletion(file: TAbstractFile): Promise<boolean> {
		return this.promptForDeletion(file)
	}

	async renameFile(file: TAbstractFile, newPath: string): Promise<void> {
		const [from, to] = [file.path, normalizePath(newPath)]
		try {
			await this.app.$client.call({ type: "vault.move", from, to })
		} catch (error) {
			if (!isUnsupported(error)) throw error
			await this.app.vault.rename(file, to)
		}
	}

	promptForDeletion(file: TAbstractFile): Promise<boolean> {
		return new Promise((resolve, reject) => {
			let deleted = false
			new ConfirmationModal(this.app)
				.setTitle(`Delete "${file.name}"?`)
				.addButton((button) =>
					button
						.setButtonText("Delete")
						.setWarning()
						.onClick(async () => {
							try {
								deleted = await this.trashFile(file)
							} catch (error) {
								reject(error)
							}
						}),
				)
				.addCancelButton()
				.setCloseCallback(() => resolve(deleted))
				.open()
		})
	}

	async trashFile(file: TAbstractFile): Promise<boolean> {
		await this.app.vault.trash(file, false)
		return true
	}

	generateMarkdownLink(file: TFile, sourcePath: string, subpath = "", alias = ""): string {
		const path =
			file.path === sourcePath && subpath
				? ""
				: this.app.metadataCache.fileToLinktext(file, sourcePath)
		const link = `[[${path}${subpath}${alias && alias !== path ? `|${alias}` : ""}]]`
		return file.extension === "md" ? link : `!${link}`
	}

	async processFrontMatter(
		file: TFile,
		callback: (frontmatter: Record<string, unknown>) => void,
	): Promise<void> {
		await this.app.vault.process(file, (content) => {
			const info = getFrontMatterInfo(content)
			const parsed = info.exists ? parseYaml(info.frontmatter) : null
			const frontmatter = (parsed ?? {}) as Record<string, unknown>
			callback(frontmatter)
			const body = content.slice(info.contentStart)
			if (Object.keys(frontmatter).length === 0) return body
			return frontmatterText(stringifyYaml(frontmatter)) + body
		})
	}

	async getAvailablePathForAttachment(filename: string, sourcePath?: string): Promise<string> {
		const { basename, extension } = splitExtension(filename)
		const folder = sourcePath ? parentPath(normalizePath(sourcePath)) : "/"
		return this.app.vault.getAvailablePath(joinPath(folder, basename), extension)
	}

	/** Undocumented older name that plugins still call. */
	getAvailablePathForAttachments(
		basename: string,
		extension: string,
		file: TFile | null,
	): Promise<string> {
		return this.getAvailablePathForAttachment(`${basename}.${extension}`, file?.path)
	}
}
