import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto"
import { createReadStream, existsSync, readFileSync, statSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { pipeline } from "node:stream/promises"

const USAGE = `usage: bun scripts/packaging/manifest.ts <folder of the packages> <owner/repository> <private key file> <notes file>
PITAYA_UPDATES_KEY has to be the public key that the packages were built with.`

/** The names that the scripts of this folder give, and how the app of each platform installs them. */
const PACKAGES = {
	"darwin-arm64": { type: "zip", file: "Pitaya-mac-arm64.zip" },
	"win32-x64": { type: "nsis", file: "Pitaya-windows-x64.exe" },
	"linux-x64": { type: "appimage", file: "Pitaya-linux-x64.AppImage" },
}

function fail(message: string): never {
	console.error(message)
	process.exit(1)
}

async function sha256(path: string): Promise<string> {
	const hash = createHash("sha256")
	await pipeline(createReadStream(path), hash)
	return hash.digest("hex")
}

const [folder, repository, keyFile, notesFile] = process.argv.slice(2)
const expectedKey = process.env.PITAYA_UPDATES_KEY
if (!folder || !repository || !keyFile || !notesFile || !expectedKey) fail(USAGE)

const key = createPrivateKey(readFileSync(keyFile))
const publicKey = createPublicKey(key).export({ format: "der", type: "spki" }).toString("base64")
if (key.asymmetricKeyType !== "ed25519") fail(`${keyFile} is not an Ed25519 key`)
if (publicKey !== expectedKey) fail(`Apps with this PITAYA_UPDATES_KEY do not accept ${keyFile}`)

const workspace = readFileSync(resolve(import.meta.dir, "../../Cargo.toml"), "utf8")
const version = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms.exec(workspace)?.[1]
if (!version) fail("Cargo.toml has no version")

const available = Object.entries(PACKAGES).filter(([, { file }]) => existsSync(join(folder, file)))
if (!available.length) fail(`${folder} holds no package`)
const platforms = await Promise.all(
	available.map(async ([platform, { type, file }]) => {
		const path = join(folder, file)
		const url = `https://github.com/${repository}/releases/download/v${version}/${file}`
		return [platform, { type, url, sha256: await sha256(path), size: statSync(path).size }]
	}),
)

const manifest = {
	version,
	channel: version.includes("-") ? "beta" : "stable",
	releasedAt: new Date().toISOString(),
	notes: readFileSync(notesFile, "utf8").trim(),
	platforms: Object.fromEntries(platforms),
}
const bytes = Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`)
writeFileSync(join(folder, "pitaya-update.json"), bytes)
writeFileSync(
	join(folder, "pitaya-update.json.sig"),
	`${sign(null, bytes, key).toString("base64")}\n`,
)
console.log(`${version} (${manifest.channel}) for ${available.map(([name]) => name).join(", ")}`)
