declare global {
	var __PITAYA_REGISTRY_REPO__: string | undefined
}

const DEFAULT_REGISTRY_REPO = "cortex-md/registry"

export function getRegistryRepo(): string {
	return globalThis.__PITAYA_REGISTRY_REPO__ || DEFAULT_REGISTRY_REPO
}

export function registryFileUrl(branch: "main" | "data", fileName: string): string {
	return `https://raw.githubusercontent.com/${getRegistryRepo()}/${branch}/${fileName}`
}
