export function normalizePath(path: string): string {
	const normalized = path
		.replace(/[\u00a0\u202f]/g, " ")
		.replace(/[\\/]+/g, "/")
		.replace(/^\/+|\/+$/g, "")
		.normalize("NFC")
	return normalized === "" ? "/" : normalized
}

export function fileName(path: string): string {
	return path.slice(path.lastIndexOf("/") + 1)
}

export function parentPath(path: string): string {
	const slash = path.lastIndexOf("/")
	return slash === -1 ? "/" : path.slice(0, slash)
}

export function splitExtension(name: string): { basename: string; extension: string } {
	const dot = name.lastIndexOf(".")
	if (dot <= 0) return { basename: name, extension: "" }
	return { basename: name.slice(0, dot), extension: name.slice(dot + 1).toLowerCase() }
}

export function joinPath(folder: string, name: string): string {
	return folder === "/" || folder === "" ? name : `${folder}/${name}`
}

export function parseLinktext(linktext: string): { path: string; subpath: string } {
	const text = linktext.replace(/\u00a0/g, " ").normalize("NFC")
	const hash = text.indexOf("#")
	if (hash === -1) return { path: text, subpath: "" }
	return { path: text.slice(0, hash), subpath: text.slice(hash) }
}

export function getLinkpath(linktext: string): string {
	return parseLinktext(linktext).path
}

/** The path inside the vault of an absolute path of the computer, or null when it is outside. */
export function vaultPathOf(path: string, vaultFolder: string | null): string | null {
	if (vaultFolder === null) return null
	const folder = normalizePath(vaultFolder)
	const target = normalizePath(path)
	return target.startsWith(`${folder}/`) && !target.split("/").includes("..")
		? target.slice(folder.length + 1)
		: null
}
