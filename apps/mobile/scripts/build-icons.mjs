import { readdirSync, readFileSync, writeFileSync } from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"

const ASSETS = fileURLToPath(new URL("../../../crates/icons/assets/", import.meta.url))
const OUTPUT = fileURLToPath(new URL("../src/components/ui/icons.generated.ts", import.meta.url))
const SHAPES = /<(?:circle|ellipse|g|image|line|path|polygon|polyline|rect|text|use)\b/g

function attribute(svg, name) {
	return new RegExp(`\\s${name}="([^"]+)"`).exec(svg)?.[1]
}

function buildIcons() {
	const icons = readdirSync(ASSETS)
		.filter((file) => file.endsWith(".svg"))
		.sort()
		.map((file) => {
			const svg = readFileSync(path.join(ASSETS, file), "utf8")
			const shapes = svg.match(SHAPES) ?? []
			if (shapes.length !== 1 || shapes[0] !== "<path") {
				throw new Error(`${file} must hold one path and no other shape, found: ${shapes.join(" ")}`)
			}
			const drawing = svg.slice(svg.indexOf("<path"))
			const parts = [
				`d: "${attribute(drawing, "d")}"`,
				`frame: "${attribute(svg, "viewBox")}"`,
				...(attribute(drawing, "stroke-width")
					? [`stroke: ${Number(attribute(drawing, "stroke-width"))}`]
					: []),
				...(attribute(drawing, "fill") ? ["filled: true"] : []),
			]
			return `\t"${path.basename(file, ".svg")}": { ${parts.join(", ")} },`
		})
	return `export const ICONS = {\n${icons.join("\n")}\n} as const\n`
}

const icons = buildIcons()
if (!process.argv.includes("--check")) writeFileSync(OUTPUT, icons)
else if (readFileSync(OUTPUT, "utf8") !== icons) {
	console.error("icons.generated.ts differs from crates/icons. Run `bun run icons`.")
	process.exit(1)
}
