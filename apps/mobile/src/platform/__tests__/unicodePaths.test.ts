import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { fsApi } from "../fs"
import { vaultApi } from "../vault"
import { createInternalVaultRoot } from "../vaultRoots"
import { readDisk, resetDisk, writeDisk } from "./memoryFileSystem"

vi.mock("expo-file-system", () => import("./memoryFileSystem"))
vi.mock("expo-crypto", () => ({
	getRandomValues: (bytes: Uint8Array<ArrayBuffer>) => crypto.getRandomValues(bytes),
	randomUUID: () => crypto.randomUUID(),
}))
vi.mock("react-native", () => ({ Platform: { OS: "android" } }))
vi.mock("../../../modules/pitaya-native", () => ({ PitayaNative: null }))
vi.mock("../../../modules/pitaya-core", () => ({ PitayaCore: null }))
const NFC = "ação.md"
const NFD = NFC.normalize("NFD")
const FOLDER_NFD = "coleção".normalize("NFD")

let disk: string
let vault: string

beforeEach(() => {
	vi.spyOn(console, "warn").mockImplementation(() => undefined)
})

afterEach(() => {
	vi.restoreAllMocks()
})

let vaultCount = 0

async function openVault(options: { normalizationInsensitive: boolean }): Promise<void> {
	resetDisk(options)
	const name = `Vault ${++vaultCount}`
	vault = await createInternalVaultRoot(name)
	disk = `/document/Pitaya/Vaults/${name}`
}

function notesOnDisk(): Record<string, string> {
	return Object.fromEntries(
		Object.entries(readDisk(disk)).filter(([path]) => !path.startsWith(".pitaya/")),
	)
}

describe.each([
	{ disk: "a disk that keeps both spellings (Android)", normalizationInsensitive: false },
	{ disk: "a disk that treats spellings as one (iOS)", normalizationInsensitive: true },
])("decomposed names on $disk", ({ normalizationInsensitive }) => {
	beforeEach(() => openVault({ normalizationInsensitive }))

	it("lists, scans and opens the note under its NFC path", async () => {
		writeDisk(`${disk}/${FOLDER_NFD}/${NFD}`, "text")
		const folder = `${vault}/${FOLDER_NFD.normalize("NFC")}`

		const scanned = await vaultApi.scanVault(vault)
		expect(scanned.map((file) => [file.path, file.name])).toEqual([
			[folder, "coleção"],
			[`${folder}/${NFC}`, NFC],
		])
		expect((await fsApi.listDir(folder)).map((file) => file.path)).toEqual([`${folder}/${NFC}`])
		expect(await fsApi.readFile(`${folder}/${NFC}`)).toBe("text")
		expect(await fsApi.readFile(`${vault}/${FOLDER_NFD}/${NFD}`)).toBe("text")
	})

	it("saves into the existing file instead of creating a second one", async () => {
		writeDisk(`${disk}/${NFD}`, "old")

		await fsApi.writeFile(`${vault}/${NFC}`, "new")

		expect(notesOnDisk()).toEqual({ [NFD]: "new" })
	})

	it("creates new notes with NFC names", async () => {
		await fsApi.writeFile(`${vault}/${NFD}`, "text")

		expect(notesOnDisk()).toEqual({ [NFC]: "text" })
	})

	it("renames and deletes the file on disk", async () => {
		writeDisk(`${disk}/${NFD}`, "text")

		await fsApi.renameFile(`${vault}/${NFC}`, `${vault}/other.md`)
		expect(notesOnDisk()).toEqual({ "other.md": "text" })

		writeDisk(`${disk}/${NFD}`, "text")
		await fsApi.deleteFile(`${vault}/${NFC}`)
		expect(notesOnDisk()).toEqual({ "other.md": "text" })
	})
})

it("shows the NFC file when the disk holds both spellings", async () => {
	await openVault({ normalizationInsensitive: false })
	writeDisk(`${disk}/${NFD}`, "decomposed")
	writeDisk(`${disk}/${NFC}`, "composed")

	expect((await vaultApi.scanVault(vault)).map((file) => file.path)).toEqual([`${vault}/${NFC}`])
	expect(await fsApi.readFile(`${vault}/${NFC}`)).toBe("composed")
	expect(notesOnDisk()).toEqual({ [NFD]: "decomposed", [NFC]: "composed" })
	expect(console.warn).toHaveBeenCalled()
})
