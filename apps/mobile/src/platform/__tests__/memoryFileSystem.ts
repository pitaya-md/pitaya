type Node = Uint8Array | "directory"

const encoder = new TextEncoder()
const nodes = new Map<string, Node>()
let insensitive = false
let clock = 1

const documentUri = "file:///document"

function split(uri: string): string[] {
	return uri
		.replace(/^file:\/\//u, "")
		.split("/")
		.filter(Boolean)
		.map(decodeURIComponent)
}

function toKey(segments: string[]): string {
	return `/${segments.join("/")}`
}

function storedKey(segments: string[]): string {
	const key = toKey(segments)
	if (!insensitive || nodes.has(key)) return key
	const canonical = key.normalize("NFC")
	return [...nodes.keys()].find((candidate) => candidate.normalize("NFC") === canonical) ?? key
}

const modified = new Map<string, number>()

function put(key: string, node: Node): void {
	const parent = key.slice(0, key.lastIndexOf("/"))
	if (parent && !nodes.has(parent)) put(parent, "directory")
	nodes.set(key, node)
	modified.set(key, ++clock)
}

function removeTree(key: string): void {
	for (const candidate of [...nodes.keys()]) {
		if (candidate === key || candidate.startsWith(`${key}/`)) nodes.delete(candidate)
	}
}

abstract class Entry {
	protected segments: string[]

	constructor(...parts: (string | Entry)[]) {
		this.segments = parts.flatMap((part, index) => {
			if (part instanceof Entry) return part.segments
			return index === 0 ? split(part) : part.split("/").filter(Boolean)
		})
	}

	get key(): string {
		return storedKey(this.segments)
	}

	get uri(): string {
		return `file:///${this.segments.map(encodeURIComponent).join("/")}`
	}

	get name(): string {
		return this.segments.at(-1) ?? ""
	}

	get parentDirectory(): Directory {
		return new Directory(`file:///${this.segments.slice(0, -1).map(encodeURIComponent).join("/")}`)
	}

	delete(): void {
		if (!nodes.has(this.key)) throw new Error(`Missing ${this.uri}`)
		removeTree(this.key)
	}

	info() {
		const node = nodes.get(this.key)
		return {
			exists: node !== undefined,
			modificationTime: modified.get(this.key) ?? null,
			creationTime: 1,
			size: node instanceof Uint8Array ? node.byteLength : 0,
		}
	}

	async move(target: Entry, options: { overwrite?: boolean } = {}): Promise<void> {
		const from = this.key
		if (!nodes.has(from)) throw new Error(`Missing ${this.uri}`)
		if (nodes.has(target.key) && target.key !== from && !options.overwrite) {
			throw new Error(`Exists ${target.uri}`)
		}
		const moved = [...nodes].filter(([key]) => key === from || key.startsWith(`${from}/`))
		removeTree(from)
		const to = target.key
		for (const [key, node] of moved) put(`${to}${key.slice(from.length)}`, node)
		this.segments = target.segments
	}
}

export class File extends Entry {
	get exists(): boolean {
		return nodes.get(this.key) instanceof Uint8Array
	}

	get size(): number {
		return this.info().size
	}

	private read(): Uint8Array {
		const node = nodes.get(this.key)
		if (!(node instanceof Uint8Array)) throw new Error(`Missing ${this.uri}`)
		return node
	}

	async bytes(): Promise<Uint8Array> {
		return this.read()
	}

	async text(): Promise<string> {
		return new TextDecoder().decode(this.read())
	}

	async write(content: string | Uint8Array): Promise<void> {
		await new Promise((resolve) => setTimeout(resolve))
		put(this.key, typeof content === "string" ? encoder.encode(content) : content.slice())
	}
}

export class Directory extends Entry {
	get exists(): boolean {
		return nodes.get(this.key) === "directory"
	}

	create(): void {
		if (!this.exists) put(this.key, "directory")
	}

	createDirectory(name: string): Directory {
		const directory = new Directory(this, name)
		directory.create()
		return directory
	}

	createFile(name: string): File {
		const file = new File(this, name)
		put(file.key, encoder.encode(""))
		return file
	}

	list(): (File | Directory)[] {
		if (!this.exists) throw new Error(`Missing ${this.uri}`)
		const prefix = `${this.key}/`
		return [...nodes].flatMap(([key, node]) => {
			const name = key.slice(prefix.length)
			if (!key.startsWith(prefix) || name.includes("/")) return []
			return [node === "directory" ? new Directory(this, name) : new File(this, name)]
		})
	}
}

export const Paths = {
	document: new Directory(documentUri),
	info: (uri: string) => {
		const node = nodes.get(storedKey(split(uri)))
		return { exists: node !== undefined, isDirectory: node === "directory" }
	},
}

export function resetDisk(options: { normalizationInsensitive: boolean }): void {
	nodes.clear()
	insensitive = options.normalizationInsensitive
	put("/document", "directory")
}

export function writeDisk(path: string, content: string): void {
	put(path, encoder.encode(content))
}

export function removeFromDisk(path: string): void {
	removeTree(path)
}

export function readDisk(directory: string): Record<string, string> {
	const prefix = `${directory}/`
	return Object.fromEntries(
		[...nodes].flatMap(([key, node]) =>
			key.startsWith(prefix) && node instanceof Uint8Array
				? [[key.slice(prefix.length), new TextDecoder().decode(node)]]
				: [],
		),
	)
}
