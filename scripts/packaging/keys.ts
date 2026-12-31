import { generateKeyPairSync } from "node:crypto"
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"

const [folder] = process.argv.slice(2)
if (!folder) {
	console.error("usage: bun scripts/packaging/keys.ts <folder outside of the repository>")
	process.exit(2)
}

const { publicKey, privateKey } = generateKeyPairSync("ed25519")
const secret = privateKey.export({ format: "pem", type: "pkcs8" })
const known = publicKey.export({ format: "der", type: "spki" }).toString("base64")
const secretFile = join(folder, "pitaya-updates.pem")

mkdirSync(folder, { recursive: true, mode: 0o700 })
writeFileSync(secretFile, secret, { mode: 0o600, flag: "wx" })
console.log(`${secretFile} signs releases. Keep it secret, and keep a copy: installed apps only accept
updates that it signed.

Build the app with
PITAYA_UPDATES_KEY=${known}`)
