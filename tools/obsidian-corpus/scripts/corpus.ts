import { createHash } from "node:crypto"
import { fileURLToPath } from "node:url"

export const corpusPath = fileURLToPath(new URL("../corpus.json", import.meta.url))
export const cachePath = fileURLToPath(new URL("../cache", import.meta.url))

export const pluginFiles = ["main.js", "manifest.json", "styles.css"] as const
export type PluginFile = (typeof pluginFiles)[number]

export interface PinnedPlugin {
	id: string
	repo: string
	version: string
	downloads: number
	/** A plugin without styles has no `styles.css`. */
	sha256: { "main.js": string; "manifest.json": string; "styles.css"?: string }
}

export function sha256(bytes: Uint8Array): string {
	return createHash("sha256").update(bytes).digest("hex")
}

export function releaseUrl(repo: string, version: string, file: PluginFile): string {
	return `https://github.com/${repo}/releases/download/${version}/${file}`
}

/** `null` when the release does not have the file. */
export async function hashRelease(
	repo: string,
	version: string,
	file: PluginFile,
): Promise<string | null> {
	const response = await fetch(releaseUrl(repo, version, file))
	if (response.status === 404) return null
	if (!response.ok) throw new Error(`${response.status} ${response.url}`)
	return sha256(new Uint8Array(await response.arrayBuffer()))
}

export async function fetchBytes(url: string): Promise<Uint8Array> {
	const response = await fetch(url)
	if (!response.ok) throw new Error(`${response.status} ${url}`)
	return new Uint8Array(await response.arrayBuffer())
}

export async function mapPool<Input, Output>(
	inputs: readonly Input[],
	size: number,
	run: (input: Input) => Promise<Output>,
): Promise<Output[]> {
	const outputs = new Array<Output>(inputs.length)
	let next = 0
	await Promise.all(
		Array.from({ length: Math.min(size, inputs.length) }, async () => {
			while (next < inputs.length) {
				const index = next++
				outputs[index] = await run(inputs[index] as Input)
			}
		}),
	)
	return outputs
}
