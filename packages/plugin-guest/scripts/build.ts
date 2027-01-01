import { resolve } from "node:path"

const root = resolve(import.meta.dir, "..")
const outputDirectory = resolve(process.argv[2] ?? resolve(root, "dist"))

/** Bun would replace Node's modules with its own copies, which miss members that plugins use. */
const nodePackages: Record<string, string> = {
	assert: "assert/build/assert.js",
	buffer: "buffer/index.js",
	events: "events/events.js",
	path: "path-browserify",
	punycode: "punycode/punycode.js",
	querystring: "querystring-es3",
	stream: "stream-browserify",
	string_decoder: "string_decoder/lib/string_decoder.js",
	url: "url/url.js",
	util: "util/util.js",
}

/**
 * `guest.js` is for computers and `phone.js` for phones. `intl.js` is for engines without `Intl`.
 * Bun writes CommonJS, and each bundle has to evaluate to its default export without modules.
 */
async function bundle(name: string, entry: string): Promise<void> {
	const result = await Bun.build({
		entrypoints: [resolve(root, entry)],
		target: "browser",
		format: "cjs",
		minify: { syntax: true, whitespace: true, identifiers: false },
		plugins: [
			{
				name: "resolve",
				setup(build) {
					const pluginApi = resolve(root, "../plugin-api/src/index.ts")
					build.onResolve({ filter: /^@pitaya\.md\/api$/ }, () => ({ path: pluginApi }))
					const names = Object.keys(nodePackages).join("|")
					build.onResolve({ filter: new RegExp(`^(node:)?(${names})/?$`) }, ({ path }) => {
						const id = nodePackages[path.replace(/^node:|\/$/g, "")] as string
						return { path: Bun.resolveSync(id, root) }
					})
				},
			},
		],
		define: { "process.env.NODE_ENV": '"production"' },
	})
	const [output] = result.outputs
	if (!output || result.outputs.length !== 1) throw new Error(`${entry} has to become one file`)
	const text = `(function () {
	var module = { exports: {} }
	;(function (module, exports) {
${await output.text()}
	})(module, module.exports)
	return module.exports.default
})()
`
	const file = resolve(outputDirectory, name)
	await Bun.write(file, text)
	console.log(`${file} ${(text.length / 1024).toFixed(0)} KB`)
}

await Promise.all([
	bundle("guest.js", "src/index.ts"),
	bundle("phone.js", "src/phone.ts"),
	bundle("intl.js", "src/intl/index.ts"),
])
