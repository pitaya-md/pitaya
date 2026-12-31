import { readFile, writeFile } from "node:fs/promises"
import {
	corpusPath,
	fetchBytes,
	hashRelease,
	mapPool,
	type PinnedPlugin,
	pluginFiles,
} from "./corpus.ts"

const CORPUS_SIZE = 100

interface CommunityPlugin {
	id: string
	repo: string
}

type DownloadStats = Record<string, Record<string, number> & { downloads: number }>

const [pluginsPath, statsPath] = process.argv.slice(2)
if (!pluginsPath || !statsPath) {
	throw new Error("usage: bun run pin <community-plugins.json> <community-plugin-stats.json>")
}

const [plugins, stats] = await Promise.all([
	readFile(pluginsPath, "utf8").then((text) => JSON.parse(text) as CommunityPlugin[]),
	readFile(statsPath, "utf8").then((text) => JSON.parse(text) as DownloadStats),
])

const ranked = plugins
	.map((plugin) => ({ ...plugin, downloads: stats[plugin.id]?.downloads ?? 0 }))
	.sort((left, right) => right.downloads - left.downloads)
	.slice(0, CORPUS_SIZE)

async function currentVersion(repo: string): Promise<string> {
	const bytes = await fetchBytes(`https://raw.githubusercontent.com/${repo}/HEAD/manifest.json`)
	const manifest = JSON.parse(new TextDecoder().decode(bytes)) as { version: string }
	return manifest.version
}

const pinned = await mapPool(ranked, 8, async ({ id, repo, downloads }): Promise<PinnedPlugin> => {
	const version = await currentVersion(repo)
	const [main, manifest, styles] = await Promise.all(
		pluginFiles.map((file) => hashRelease(repo, version, file)),
	)
	if (!main || !manifest) throw new Error(`${id} has no release files`)
	return {
		id,
		repo,
		version,
		downloads,
		sha256: {
			"main.js": main,
			"manifest.json": manifest,
			...(styles && { "styles.css": styles }),
		},
	}
})

await writeFile(corpusPath, `${JSON.stringify(pinned, null, "\t")}\n`)
console.log(`pinned ${pinned.length} plugins`)
