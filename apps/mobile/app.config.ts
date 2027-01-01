import type { ConfigContext, ExpoConfig } from "expo/config"
import { AndroidConfig, withAndroidManifest } from "expo/config-plugins"

const isProduction = process.env.APP_VARIANT === "production"

type PluginEntry = NonNullable<ExpoConfig["plugins"]>[number]

function withCleartextInDevelopment(plugin: PluginEntry): PluginEntry {
	if (isProduction || !Array.isArray(plugin) || plugin[0] !== "expo-build-properties") return plugin
	const options = (plugin[1] ?? {}) as { android?: Record<string, unknown> }
	return [plugin[0], { ...options, android: { ...options.android, usesCleartextTraffic: true } }]
}

/** HTTP only to the servers of the lists of revoked certificates. The file is in `pitaya-core`. */
function withRevocationLists(config: ExpoConfig): ExpoConfig {
	return withAndroidManifest(config, (mod) => {
		const application = AndroidConfig.Manifest.getMainApplicationOrThrow(mod.modResults)
		application.$["android:networkSecurityConfig"] = "@xml/network_security_config"
		return mod
	})
}

export default ({ config }: ConfigContext): ExpoConfig => {
	const app: ExpoConfig = {
		...config,
		name: config.name ?? "Pitaya",
		slug: config.slug ?? "Pitaya",
		plugins: config.plugins?.map(withCleartextInDevelopment),
	}
	return isProduction ? withRevocationLists(app) : app
}
