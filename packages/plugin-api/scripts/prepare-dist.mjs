import { copyFileSync, readdirSync, readFileSync, writeFileSync } from "node:fs"

const distUrl = new URL("../dist/", import.meta.url)
const globalsSourceUrl = new URL("../src/globals.d.ts", import.meta.url)
const importsWithoutExtension = /(from |import\()"(\.\/[\w-]+)"/g
const globalsReference = '/// <reference path="./globals.d.ts" />\n'

for (const name of readdirSync(distUrl).filter((name) => /\.(js|d\.ts)$/.test(name))) {
	const fileUrl = new URL(name, distUrl)
	const source = readFileSync(fileUrl, "utf8")
	const resolvable = source.replace(importsWithoutExtension, '$1"$2.js"')
	const reference =
		name === "index.d.ts" && !source.startsWith(globalsReference) ? globalsReference : ""
	writeFileSync(fileUrl, `${reference}${resolvable}`)
}

copyFileSync(globalsSourceUrl, new URL("globals.d.ts", distUrl))
