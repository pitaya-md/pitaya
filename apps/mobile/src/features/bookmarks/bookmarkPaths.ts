import {
	isMarkdownPath,
	isPathOrDescendant,
	normalizePath,
	normalizeUnicode,
	toVaultRelativePath,
	VAULT_CONFIG_DIR,
} from "@pitaya/platform/utils"

/** The path that a bookmark keeps, for a note of the vault given with or without its root. */
export function toBookmarkPath(vaultPath: string | null | undefined, path: string): string {
	if (!vaultPath) throw new Error("No vault is open")
	const normalized = normalizeUnicode(normalizePath(path.trim().replaceAll("\\", "/")))
	const isAbsolute = normalized.startsWith("/")
	const relative = isAbsolute
		? toVaultRelativePath(normalized, vaultPath)
		: normalized.replace(/^\.\/+/, "")
	const isInside = relative?.split("/").every((part) => part && part !== "." && part !== "..")
	if (
		!relative ||
		!isInside ||
		!isMarkdownPath(relative) ||
		isPathOrDescendant(relative, VAULT_CONFIG_DIR)
	) {
		throw new Error("Bookmarks only support Markdown files inside the active vault")
	}
	return relative
}
