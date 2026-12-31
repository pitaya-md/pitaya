import { mkdir, readFile, writeFile } from "node:fs/promises"
import { join } from "node:path"
import {
	cachePath,
	corpusPath,
	fetchBytes,
	mapPool,
	type PinnedPlugin,
	type PluginFile,
	pluginFiles,
	releaseUrl,
	sha256,
} from "./corpus.ts"

const corpus = JSON.parse(await readFile(corpusPath, "utf8")) as PinnedPlugin[]

async function cachedHash(path: string): Promise<string | null> {
	return readFile(path).then(sha256, () => null)
}

async function ensureFile(plugin: PinnedPlugin, file: PluginFile): Promise<boolean> {
	const directory = join(cachePath, plugin.id)
	const path = join(directory, file)
	const expected = plugin.sha256[file]
	if ((await cachedHash(path)) === expected) return false
	const bytes = await fetchBytes(releaseUrl(plugin.repo, plugin.version, file))
	const actual = sha256(bytes)
	if (actual !== expected) {
		throw new Error(`${plugin.id}/${file} is ${actual}, but corpus.json pins ${expected}`)
	}
	await mkdir(directory, { recursive: true })
	await writeFile(path, bytes)
	return true
}

const files = corpus.flatMap((plugin) =>
	pluginFiles.filter((file) => plugin.sha256[file]).map((file) => ({ plugin, file })),
)
const downloaded = await mapPool(files, 8, ({ plugin, file }) => ensureFile(plugin, file))
console.log(`${corpus.length} plugins ready, ${downloaded.filter(Boolean).length} files downloaded`)
