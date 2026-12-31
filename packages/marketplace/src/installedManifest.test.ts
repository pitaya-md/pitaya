import { expect, it } from "vitest"

import { readInstalledManifest } from "./installedManifest"

it("still reads a theme that was installed with the earlier manifest", async () => {
	const files: Record<string, string> = {
		"/new/pitaya.json": "new",
		"/new/manifest.json": "earlier",
		"/old/manifest.json": "earlier",
	}
	const readFile = async (path: string) => files[path] ?? Promise.reject(new Error(path))
	expect(await readInstalledManifest("/new", readFile)).toBe("new")
	expect(await readInstalledManifest("/old", readFile)).toBe("earlier")
	await expect(readInstalledManifest("/none", readFile)).rejects.toThrow("/none/pitaya.json")
})
