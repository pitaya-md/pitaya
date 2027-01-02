import { fileURLToPath } from "node:url"
import { defineConfig } from "vitest/config"

const fromRoot = (path: string) => fileURLToPath(new URL(path, import.meta.url))

export default defineConfig({
	test: {
		projects: [
			{
				test: {
					name: "mobile",
					root: fromRoot("apps/mobile"),
					environment: "node",
					globals: true,
					include: ["src/**/*.test.{ts,tsx}"],
					alias: { "@": fromRoot("apps/mobile/src") },
				},
			},
		],
	},
})
