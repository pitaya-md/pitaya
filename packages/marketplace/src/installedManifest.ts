const manifestFile = "pitaya.json"
/** What themes had before. Vaults have some that were made of themes of Obsidian. */
const earlierManifestFile = "manifest.json"

/** The text of the manifest of an installed extension. */
export function readInstalledManifest(
	root: string,
	readFile: (path: string) => Promise<string>,
): Promise<string> {
	return readFile(`${root}/${manifestFile}`).catch((error: unknown) =>
		readFile(`${root}/${earlierManifestFile}`).catch(() => Promise.reject(error)),
	)
}
