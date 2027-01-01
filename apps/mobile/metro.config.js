const { getDefaultConfig } = require("expo/metro-config")

const config = getDefaultConfig(__dirname)

config.transformer.babelTransformerPath = require.resolve("./metro.babel-transformer.cjs")

module.exports = config
