const defaultSiteUrl = "https://pitaya.software"
const configuredSiteUrl = import.meta.env.SITE_URL?.trim()
const siteUrl = (configuredSiteUrl || defaultSiteUrl).replace(/\/$/, "")

export const siteConfig = {
	name: "Pitaya",
	url: siteUrl,
	title: "Pitaya — A local-first Markdown workspace",
	description:
		"A fast, open-source Markdown workspace for writing, organizing, syncing, and extending the knowledge you own.",
	ogImage: `${siteUrl}/og-image.png`,
	githubUrl: "https://github.com/pitaya-md",
	appRepoUrl: "https://github.com/pitaya-md/pitaya",
	registryRepoUrl: "https://github.com/cortex-md/registry",
	locale: "en_US",
} as const
