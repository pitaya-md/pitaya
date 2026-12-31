import { parseCommunityThemeManifest, readInstalledManifest } from "@pitaya/theme"
import { describe, expect, it } from "vitest"

function createManifest(partial: Record<string, unknown> = {}): string {
	return JSON.stringify({
		id: "quiet-theme",
		name: "quiet-theme",
		displayName: "Quiet Theme",
		author: "Pitaya",
		version: "1.0.0",
		colorschemes: {
			dark: "dark.css",
			light: "light.css",
		},
		...partial,
	})
}

describe("community theme manifest", () => {
	it("accepts manifests without an API version", () => {
		expect(parseCommunityThemeManifest(createManifest())).toEqual({
			id: "quiet-theme",
			name: "quiet-theme",
			displayName: "Quiet Theme",
			author: "Pitaya",
			version: "1.0.0",
			colorschemes: {
				dark: "dark.css",
				light: "light.css",
			},
		})
	})

	it("rejects invalid JSON and unsafe stylesheet paths", () => {
		expect(() => parseCommunityThemeManifest("{")).toThrow("Theme manifest is not valid JSON")
		expect(() =>
			parseCommunityThemeManifest(
				createManifest({
					colorschemes: {
						dark: "../dark.css",
						light: "light.css",
					},
				}),
			),
		).toThrow("Dark theme path must be relative and safe")
	})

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
})
