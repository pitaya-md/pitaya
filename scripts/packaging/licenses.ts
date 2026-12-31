import { spawnSync } from "node:child_process"
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs"
import { dirname, join, resolve } from "node:path"

interface Package {
	name: string
	version: string
	license: string
	source: string
	authors: string[]
	directory: string
}

interface CargoPackage {
	id: string
	name: string
	version: string
	license: string | null
	repository: string | null
	source: string | null
	authors: string[]
	manifest_path: string
}

interface CargoMetadata {
	packages: CargoPackage[]
	resolve: {
		nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[]
	}
}

interface NodeManifest {
	name: string
	version: string
	license?: string
	author?: string | { name: string }
	repository?: string | { url: string }
	dependencies?: Record<string, string>
}

const ROOT = resolve(import.meta.dir, "../..")
const RULE = "=".repeat(80)
/** The terms, and beside them what the authors want to be told with them. */
const TERMS_NAME = /^(un)?licen[cs]e|^copying/i
const NOTICE_NAME = /^copyright|^notice/i
/** A file that only says which licence it is has no more than a few lines. */
const SHORTEST_TERMS = 400
const SOURCE_NAME = /\.(rs|js|ts|json|toml|py|c|h|cc|cpp|go)$/i
/** What a package brings for its own tests is not in the app. */
const UNUSED_FOLDERS = new Set(["tests", "test", "fixtures", "benches", "examples", "node_modules"])

const MIT_TERMS = `Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`

function fail(message: string): never {
	console.error(message)
	process.exit(1)
}

/** Every Rust package that becomes part of the app on `target`. */
function rustPackages(target: string): Package[] {
	const result = spawnSync(
		"cargo",
		[
			...["metadata", "--format-version", "1", "--locked", "--filter-platform", target],
			...(target.includes("linux") ? ["--features", "pitaya/linux-windows"] : []),
		],
		{ cwd: ROOT, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
	)
	if (result.status !== 0) fail(result.stderr)
	const metadata: CargoMetadata = JSON.parse(result.stdout)
	const packages = new Map(metadata.packages.map((entry) => [entry.id, entry]))
	const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]))
	const app = metadata.packages.find((entry) => entry.name === "pitaya" && !entry.source)
	const waiting = [app?.id ?? fail("The workspace has no package pitaya")]
	const seen = new Set<string>()
	const found: Package[] = []
	for (let id = waiting.pop(); id; id = waiting.pop()) {
		if (seen.has(id)) continue
		seen.add(id)
		const used = nodes.get(id)?.deps.filter((dep) => dep.dep_kinds.some(({ kind }) => !kind))
		waiting.push(...(used ?? []).map((dep) => dep.pkg))
		const entry = packages.get(id)
		if (!entry?.source) continue
		found.push({
			name: entry.name,
			version: entry.version,
			license: entry.license ?? "a licence of its own",
			source: entry.repository ?? `https://crates.io/crates/${entry.name}`,
			authors: entry.authors,
			directory: dirname(entry.manifest_path),
		})
	}
	return found
}

function installedPackage(name: string, from: string): string {
	for (let folder = from; ; folder = dirname(folder)) {
		const candidate = join(folder, "node_modules", name)
		if (existsSync(join(candidate, "package.json"))) return realpathSync(candidate)
		if (folder === dirname(folder)) fail(`${name} is not installed. Run bun install first`)
	}
}

/** Every JavaScript package that the bundle for plugins can contain. */
function guestPackages(): Package[] {
	const waiting = [join(ROOT, "packages/plugin-guest")]
	const seen = new Set<string>()
	const found: Package[] = []
	for (let directory = waiting.pop(); directory; directory = waiting.pop()) {
		if (seen.has(directory)) continue
		seen.add(directory)
		const manifest: NodeManifest = JSON.parse(readFileSync(join(directory, "package.json"), "utf8"))
		for (const name of Object.keys(manifest.dependencies ?? {})) {
			waiting.push(installedPackage(name, directory))
		}
		if (!directory.includes("node_modules")) continue
		const { author, repository } = manifest
		const url = typeof repository === "string" ? repository : repository?.url
		found.push({
			name: manifest.name,
			version: manifest.version,
			license: manifest.license ?? "a licence of its own",
			source: url?.includes("://")
				? url.replace(/^git\+/, "")
				: `https://www.npmjs.com/package/${manifest.name}`,
			authors: [typeof author === "string" ? author : author?.name].filter((name) => !!name),
			directory,
		})
	}
	return found
}

function filesNamed(name: RegExp, directory: string): string[] {
	return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
		const path = join(directory, entry.name)
		if (entry.isDirectory()) return UNUSED_FOLDERS.has(entry.name) ? [] : filesNamed(name, path)
		return name.test(entry.name) && !SOURCE_NAME.test(entry.name) ? [path] : []
	})
}

function tidy(text: string): string {
	return text
		.replace(/\r\n?|\f/g, "\n")
		.replace(/[ \t]+$/gm, "")
		.replace(/^\n+|\n+$/g, "")
}

/** Some packages name a licence and forget its text. `known` are the texts of the others. */
function missingText({ name, version, license, authors }: Package, known: string[]): string {
	const apache = known.find((text) => /^\s*Apache License\n\s*Version 2\.0/.test(text))
	if (license === "Apache-2.0" && apache) return apache
	if (!/\bMIT\b/.test(license)) fail(`${name} ${version} (${license}) comes without its licence`)
	const people = authors.map((author) => author.replace(/\s*<[^>]*>/, ""))
	return `MIT License\n\nCopyright (c) ${people.join(", ") || `the authors of ${name}`}\n\n${MIT_TERMS}`
}

const [target, output] = process.argv.slice(2)
if (!target || !output) fail("usage: bun scripts/packaging/licenses.ts <Rust target> <output file>")

const packages = [...rustPackages(target), ...guestPackages()]
packages.sort((a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version))
const texts = new Map<string, Set<Package>>()
function add(text: string, owner: Package): void {
	const owners = texts.get(text) ?? new Set()
	texts.set(text, owners.add(owner))
}

function textsNamed(name: RegExp, { directory }: Package): string[] {
	return filesNamed(name, directory).map((file) => tidy(readFileSync(file, "utf8")))
}

const own = new Map(
	packages.map((entry) => {
		const terms = textsNamed(TERMS_NAME, entry)
		return [entry, terms.some((text) => text.length >= SHORTEST_TERMS) ? terms : []]
	}),
)
const known = [...own.values()].flat()
for (const [entry, brought] of own) {
	const siblings = packages.filter(
		(other) => other.source === entry.source && other.license === entry.license,
	)
	const found = brought.length ? brought : siblings.flatMap((other) => own.get(other) ?? [])
	const terms = found.length ? found : [missingText(entry, known)]
	for (const text of [...terms, ...textsNamed(NOTICE_NAME, entry)]) add(text, entry)
}

const license = readFileSync(join(ROOT, "LICENSE"), "utf8")
const byHand = readFileSync(join(ROOT, "docs/THIRD_PARTY.md"), "utf8").replace(
	/^```(text)?\n/gm,
	"",
)
const sections = [...texts].map(([text, owners]) => {
	const names = [...owners].map((entry) => `${entry.name} ${entry.version}`)
	return `${RULE}\n${names.join("\n")}\n${RULE}\n\n${text}\n`
})
const list = packages.map(
	(entry) => `${entry.name} ${entry.version}, ${entry.license}, ${entry.source}`,
)
const content = [
	`# Pitaya\n\n${tidy(license)}`,
	tidy(byHand),
	`## Packages\n\n${list.join("\n")}`,
	`## Licences of the packages\n\n${sections.join("\n")}`,
]
writeFileSync(output, `${content.join("\n\n")}\n`)
console.log(`${output}: ${packages.length} packages, ${texts.size} licences`)
