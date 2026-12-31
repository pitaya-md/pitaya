import type { HostClient } from "../client"
import { HostError } from "../client"
import type { FileTimes, PlatformInfo, VaultChange, VaultEntry, WriteMode } from "../host"
import { missingApi, reportMissing } from "../missing"
import { Events } from "./component"
import { fileName, normalizePath, parentPath, splitExtension, vaultPathOf } from "./paths"

export interface FileStats {
	ctime: number
	mtime: number
	size: number
}

export abstract class TAbstractFile {
	vault!: Vault
	path = ""
	name = ""
	parent: TFolder | null = null
	deleted = false

	$place(path: string): void {
		this.path = path
		this.name = path === "/" ? "" : fileName(path)
	}
}

export class TFile extends TAbstractFile {
	stat: FileStats = { ctime: 0, mtime: 0, size: 0 }
	basename = ""
	extension = ""

	override $place(path: string): void {
		super.$place(path)
		Object.assign(this, splitExtension(this.name))
	}
}

export class TFolder extends TAbstractFile {
	children: TAbstractFile[] = []

	isRoot(): boolean {
		return this.path === "/"
	}
}

interface Stat extends FileStats {
	type: "file" | "folder"
}

interface ListedFiles {
	files: string[]
	folders: string[]
}

function toStat(entry: VaultEntry): Stat {
	return { type: entry.kind, ctime: entry.ctime, mtime: entry.mtime, size: entry.size }
}

interface WriteOptions {
	ctime?: number
	mtime?: number
}

function fileTimes({ ctime, mtime }: WriteOptions = {}): FileTimes {
	const whole = (time: number | undefined) => (time === undefined ? null : Math.round(time))
	return { ctime: whole(ctime), mtime: whole(mtime) }
}

export class DataAdapter {
	readonly $client: HostClient
	readonly $name: string

	constructor(client: HostClient, name: string) {
		this.$client = client
		this.$name = name
	}

	getName(): string {
		return this.$name
	}

	async exists(path: string): Promise<boolean> {
		return (await this.stat(path)) !== null
	}

	async stat(path: string): Promise<Stat | null> {
		const entry = await this.$client.call<VaultEntry | null>({
			type: "vault.stat",
			path: normalizePath(path),
		})
		return entry && toStat(entry)
	}

	async list(path: string): Promise<ListedFiles> {
		const entries = await this.$client.call<VaultEntry[]>({
			type: "vault.list",
			path: normalizePath(path),
		})
		const paths = (kind: VaultEntry["kind"]) =>
			entries.filter((entry) => entry.kind === kind).map((entry) => entry.path)
		return { files: paths("file"), folders: paths("folder") }
	}

	read(path: string): Promise<string> {
		return this.$client.call({ type: "vault.read", path: normalizePath(path) })
	}

	async readBinary(path: string): Promise<ArrayBuffer> {
		const { body } = await this.$client.request({
			type: "vault.read-binary",
			path: normalizePath(path),
		})
		return body ?? new ArrayBuffer(0)
	}

	write(path: string, data: string, options?: WriteOptions): Promise<void> {
		return this.$write(path, data, "upsert", options)
	}

	writeBinary(path: string, data: ArrayBuffer, options?: WriteOptions): Promise<void> {
		return this.$writeBinary(path, data, "upsert", options)
	}

	append(path: string, data: string, options?: WriteOptions): Promise<void> {
		return this.$write(path, data, "append", options)
	}

	appendBinary(path: string, data: ArrayBuffer, options?: WriteOptions): Promise<void> {
		return this.$writeBinary(path, data, "append", options)
	}

	async process(
		path: string,
		transform: (data: string) => string,
		options?: WriteOptions,
	): Promise<string> {
		const data = transform(await this.read(path))
		await this.write(path, data, options)
		return data
	}

	getResourcePath(path: string): string {
		return `app://pitaya.local/vault/${encodeURI(normalizePath(path))}`
	}

	async mkdir(path: string): Promise<void> {
		await this.$client.call({ type: "vault.create-folder", path: normalizePath(path) })
	}

	async trashSystem(path: string): Promise<boolean> {
		await this.$delete(path, "system-trash")
		return true
	}

	trashLocal(path: string): Promise<void> {
		return this.$delete(path, "vault-trash")
	}

	rmdir(path: string, recursive: boolean): Promise<void> {
		if (recursive) return this.$delete(path, "nowhere")
		return this.list(path).then(({ files, folders }) => {
			if (files.length + folders.length > 0) throw new Error(`${path} is not empty`)
			return this.$delete(path, "nowhere")
		})
	}

	remove(path: string): Promise<void> {
		return this.$delete(path, "nowhere")
	}

	async rename(path: string, newPath: string): Promise<void> {
		await this.$client.call({
			type: "vault.rename",
			from: normalizePath(path),
			to: normalizePath(newPath),
		})
	}

	async copy(path: string, newPath: string): Promise<void> {
		await this.$writeBinary(newPath, await this.readBinary(path), "create")
	}

	getFullPath(path: string): string {
		return normalizePath(path)
	}

	async $write(path: string, text: string, mode: WriteMode, options?: WriteOptions): Promise<void> {
		await this.$client.call({
			type: "vault.write",
			path: normalizePath(path),
			text: `${text}`,
			mode,
			times: fileTimes(options),
		})
	}

	async $writeBinary(
		path: string,
		data: ArrayBuffer,
		mode: WriteMode,
		options?: WriteOptions,
	): Promise<void> {
		await this.$client.call(
			{ type: "vault.write-binary", path: normalizePath(path), mode, times: fileTimes(options) },
			data instanceof ArrayBuffer ? data : new Uint8Array(data).buffer,
		)
	}

	async $delete(path: string, to: "system-trash" | "vault-trash" | "nowhere"): Promise<void> {
		await this.$client.call({ type: "vault.delete", path: normalizePath(path), to })
	}
}

let localAdapter: FileSystemAdapter | null = null

export class FileSystemAdapter extends DataAdapter {
	/** Plugins read no other files of the computer than those of the vault. */
	static async readLocalFile(path: string): Promise<ArrayBuffer> {
		const inVault = vaultPathOf(`${path}`, localAdapter?.$basePath ?? null)
		if (!localAdapter || inVault === null) {
			throw missingApi("FileSystemAdapter.readLocalFile (outside the vault)")
		}
		return localAdapter.readBinary(inVault)
	}

	static mkdir(): Promise<void> {
		return Promise.reject(missingApi("FileSystemAdapter.mkdir"))
	}

	readonly $basePath: string | null

	constructor(client: HostClient, name: string, basePath: string | null) {
		super(client, name)
		this.$basePath = basePath
		localAdapter = this
	}

	/** Undocumented. */
	get basePath(): string {
		return this.getBasePath()
	}

	getBasePath(): string {
		if (this.$basePath === null) throw missingApi("FileSystemAdapter.getBasePath")
		return this.$basePath
	}

	override getFullPath(path: string): string {
		const separator = this.getBasePath().includes("\\") ? "\\" : "/"
		return [this.getBasePath(), ...normalizePath(path).split("/")].join(separator)
	}

	getFilePath(path: string): string {
		const path_ = this.getFullPath(path).replaceAll("\\", "/")
		return `file://${path_.startsWith("/") ? "" : "/"}${encodeURI(path_)}`
	}
}

export class CapacitorAdapter extends DataAdapter {}

export function createAdapter(client: HostClient, platform: PlatformInfo): DataAdapter {
	return platform.formFactor === "desktop"
		? new FileSystemAdapter(client, platform.vaultName, platform.vaultPath)
		: new CapacitorAdapter(client, platform.vaultName)
}

/** Settings that plugins iterate over without asking whether there is one. */
const listSettings = new Set(["mobileToolbarCommands"])

export class Vault extends Events {
	readonly $client: HostClient
	readonly adapter: DataAdapter
	readonly configDir = ".pitaya"
	#files: Map<string, TAbstractFile> | null = null
	readonly #root = new TFolder()
	readonly $cache = new Map<string, { mtime: number; text: string }>()
	readonly $config = new Map<string, unknown>()

	constructor(client: HostClient, adapter: DataAdapter) {
		super()
		this.adapter = adapter
		this.$client = client
		this.#root.vault = this
		this.#root.$place("/")
	}

	/** A plugin without the permission for it fails when it looks for a file, not when it starts. */
	get $files(): Map<string, TAbstractFile> {
		if (this.#files) return this.#files
		const entries = this.$client.query<VaultEntry[]>({ type: "vault.entries" })
		this.#files = new Map([["/", this.#root]])
		for (const entry of entries) this.$upsert(entry)
		return this.#files
	}

	get $root(): TFolder {
		return this.$files.get("/") as TFolder
	}

	getName(): string {
		return this.adapter.getName()
	}

	getRoot(): TFolder {
		return this.$root
	}

	getAbstractFileByPath(path: string): TAbstractFile | null {
		if (typeof path !== "string") return null
		return this.$files.get(path === "" ? "/" : path) ?? this.$files.get(normalizePath(path)) ?? null
	}

	getAbstractFileByPathInsensitive(path: string): TAbstractFile | null {
		const lower = normalizePath(path).toLowerCase()
		for (const [key, file] of this.$files) if (key.toLowerCase() === lower) return file
		return null
	}

	getFileByPath(path: string): TFile | null {
		const file = this.getAbstractFileByPath(path)
		return file instanceof TFile ? file : null
	}

	getFolderByPath(path: string): TFolder | null {
		const folder = this.getAbstractFileByPath(path)
		return folder instanceof TFolder ? folder : null
	}

	getAllLoadedFiles(): TAbstractFile[] {
		return [...this.$files.values()]
	}

	getAllFolders(includeRoot = false): TFolder[] {
		return this.getAllLoadedFiles().filter(
			(file): file is TFolder => file instanceof TFolder && (includeRoot || !file.isRoot()),
		)
	}

	getFiles(): TFile[] {
		return this.getAllLoadedFiles().filter((file): file is TFile => file instanceof TFile)
	}

	getMarkdownFiles(): TFile[] {
		return this.getFiles().filter((file) => file.extension === "md")
	}

	static recurseChildren(root: TFolder, callback: (file: TAbstractFile) => unknown): void {
		callback(root)
		for (const child of root.children) {
			if (child instanceof TFolder) Vault.recurseChildren(child, callback)
			else callback(child)
		}
	}

	async create(path: string, data: string, options?: WriteOptions): Promise<TFile> {
		await this.adapter.$write(path, data, "create", options)
		return this.$created(path)
	}

	async createBinary(path: string, data: ArrayBuffer, options?: WriteOptions): Promise<TFile> {
		await this.adapter.$writeBinary(path, data, "create", options)
		return this.$created(path)
	}

	async createFolder(path: string): Promise<TFolder> {
		const normalized = normalizePath(path)
		if (this.$files.has(normalized)) throw new Error("Folder already exists.")
		await this.adapter.mkdir(normalized)
		return this.$ensureFolder(normalized)
	}

	read(file: TFile): Promise<string> {
		return this.adapter.read(file.path)
	}

	async cachedRead(file: TFile): Promise<string> {
		const cached = this.$cache.get(file.path)
		if (cached?.mtime === file.stat.mtime) return cached.text
		const { mtime } = file.stat
		const text = await this.adapter.read(file.path)
		this.$cache.set(file.path, { mtime, text })
		return text
	}

	readBinary(file: TFile): Promise<ArrayBuffer> {
		return this.adapter.readBinary(file.path)
	}

	getResourcePath(file: TFile): string {
		return this.adapter.getResourcePath(file.path)
	}

	async delete(file: TAbstractFile): Promise<void> {
		await this.adapter.remove(file.path)
	}

	async trash(file: TAbstractFile, system: boolean): Promise<void> {
		if (system) await this.adapter.trashSystem(file.path)
		else await this.adapter.trashLocal(file.path)
	}

	rename(file: TAbstractFile, newPath: string): Promise<void> {
		return this.adapter.rename(file.path, newPath)
	}

	modify(file: TFile, data: string, options?: WriteOptions): Promise<void> {
		return this.adapter.$write(file.path, data, "replace", options)
	}

	modifyBinary(file: TFile, data: ArrayBuffer, options?: WriteOptions): Promise<void> {
		return this.adapter.$writeBinary(file.path, data, "replace", options)
	}

	append(file: TFile, data: string, options?: WriteOptions): Promise<void> {
		return this.adapter.append(file.path, data, options)
	}

	appendBinary(file: TFile, data: ArrayBuffer, options?: WriteOptions): Promise<void> {
		return this.adapter.appendBinary(file.path, data, options)
	}

	process(
		file: TFile,
		transform: (data: string) => string,
		options?: WriteOptions,
	): Promise<string> {
		return this.adapter.process(file.path, transform, options)
	}

	async copy(file: TAbstractFile, newPath: string): Promise<TAbstractFile> {
		if (!(file instanceof TFile)) throw missingApi("Vault.copy of a folder")
		await this.adapter.copy(file.path, newPath)
		return this.$created(newPath)
	}

	/** Undocumented, but plugins read core settings such as `attachmentFolderPath` through it. */
	getConfig(key: string): unknown {
		if (!this.$config.has(key)) reportMissing(`Vault.getConfig("${key}")`)
		return this.$config.get(key) ?? (listSettings.has(key) ? [] : undefined)
	}

	/** Undocumented. The same settings as `getConfig`, as members. */
	get config(): Record<string, unknown> {
		return new Proxy(
			{},
			{
				get: (_, key) => (typeof key === "string" ? this.getConfig(key) : undefined),
			},
		)
	}

	setConfig(key: string, value: unknown): void {
		reportMissing(`Vault.setConfig("${key}")`)
		this.$config.set(key, value)
	}

	getAvailablePath(path: string, extension: string): string {
		const suffix = extension ? `.${extension}` : ""
		let candidate = `${path}${suffix}`
		for (let index = 1; this.getAbstractFileByPathInsensitive(candidate); index++) {
			candidate = `${path} ${index}${suffix}`
		}
		return candidate
	}

	$apply(change: VaultChange): void {
		switch (change.type) {
			case "created": {
				const known = this.$files.get(change.entry.path)
				const file = this.$upsert(change.entry)
				if (!known) this.trigger("create", file)
				return
			}
			case "modified":
				this.trigger("modify", this.$upsert(change.entry))
				return
			case "deleted": {
				const file = this.$files.get(change.path)
				if (!file) return
				this.$remove(file)
				this.trigger("delete", file)
				return
			}
			case "renamed": {
				const file = this.$files.get(change.from)
				if (!file) {
					this.$apply({ type: "created", entry: change.entry })
					return
				}
				this.$move(file, change.entry.path)
				this.trigger("rename", file, change.from)
			}
		}
	}

	async $created(path: string): Promise<TFile> {
		const normalized = normalizePath(path)
		const known = this.getFileByPath(normalized)
		if (known) return known
		const stat = await this.adapter.stat(normalized)
		if (!stat) throw new HostError({ code: "not-found", message: `${normalized} was not created` })
		return this.$upsert({ path: normalized, kind: "file", ...stat }) as TFile
	}

	$upsert(entry: VaultEntry): TAbstractFile {
		if (entry.kind === "folder") return this.$ensureFolder(entry.path)
		const known = this.$files.get(entry.path)
		const file = known instanceof TFile ? known : new TFile()
		file.stat = { ctime: entry.ctime, mtime: entry.mtime, size: entry.size }
		if (file !== known) {
			file.vault = this
			file.$place(entry.path)
			this.$attach(file)
		}
		return file
	}

	$ensureFolder(path: string): TFolder {
		const known = this.$files.get(path)
		if (known instanceof TFolder) return known
		const folder = new TFolder()
		folder.vault = this
		folder.$place(path)
		this.$attach(folder)
		return folder
	}

	$attach(file: TAbstractFile): void {
		const parent = this.$ensureFolder(parentPath(file.path))
		file.parent = parent
		parent.children.push(file)
		this.$files.set(file.path, file)
	}

	$remove(file: TAbstractFile): void {
		if (file instanceof TFolder) for (const child of [...file.children]) this.$remove(child)
		file.deleted = true
		this.$files.delete(file.path)
		this.$cache.delete(file.path)
		const siblings = file.parent?.children
		siblings?.splice(siblings.indexOf(file), 1)
	}

	$move(file: TAbstractFile, path: string): void {
		const children = file instanceof TFolder ? [...file.children] : []
		const siblings = file.parent?.children
		siblings?.splice(siblings.indexOf(file), 1)
		this.$files.delete(file.path)
		this.$cache.delete(file.path)
		file.$place(path)
		this.$attach(file)
		for (const child of children) this.$move(child, `${path}/${child.name}`)
	}
}
