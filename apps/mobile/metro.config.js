const path = require("node:path")
const { getDefaultConfig } = require("expo/metro-config")

const config = getDefaultConfig(__dirname)

config.transformer.babelTransformerPath = require.resolve("./metro.babel-transformer.cjs")

const moduleAliases = {
	"isomorphic-webcrypto/src/react-native": path.resolve(__dirname, "src/platform/webcryptoShim.ts"),
}

const resolveRequest = config.resolver.resolveRequest
config.resolver.resolveRequest = (context, moduleName, platform) => {
	const alias = moduleAliases[moduleName]
	if (alias) return { filePath: alias, type: "sourceFile" }
	return (resolveRequest ?? context.resolveRequest)(context, moduleName, platform)
}

module.exports = config
