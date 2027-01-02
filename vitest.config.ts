import { fileURLToPath } from "node:url"
import { defineConfig, type TestProjectInlineConfiguration } from "vitest/config"

const fromRoot = (path: string) => fileURLToPath(new URL(path, import.meta.url))

function project(
	name: string,
	root: string,
	test: TestProjectInlineConfiguration["test"] = {},
): TestProjectInlineConfiguration {
	return {
		test: {
			name,
			root: fromRoot(root),
			environment: "node",
			globals: true,
			include: ["src/**/*.test.{ts,tsx}"],
			...test,
		},
	}
}

export default defineConfig({
	test: {
		projects: [
			project("mobile", "apps/mobile", { alias: { "@": fromRoot("apps/mobile/src") } }),
		],
	},
})
