import { getPlatform } from "@/platform"

export interface FirstRunOnboardingMarker {
	version: number
	firstRunOnboardingSeenAt: string
}

const appOnboardingMarkerFileName = "onboarding.json"

async function getAppOnboardingMarkerPath(): Promise<string> {
	const appDataDir = await getPlatform().storage.getAppDataDir()
	return `${appDataDir}/${appOnboardingMarkerFileName}`
}

async function readMarker(): Promise<Partial<FirstRunOnboardingMarker> | null> {
	let content: string
	try {
		content = await getPlatform().fs.readFile(await getAppOnboardingMarkerPath())
	} catch {
		return null
	}
	try {
		const parsed = JSON.parse(content) as unknown
		return parsed && typeof parsed === "object" ? (parsed as Partial<FirstRunOnboardingMarker>) : {}
	} catch {
		return {}
	}
}

export async function readFirstRunOnboardingSeen(): Promise<boolean> {
	return (await readMarker()) !== null
}

export async function writeFirstRunOnboardingSeen(): Promise<void> {
	const platform = getPlatform()
	const appDataDir = await platform.storage.getAppDataDir()
	const marker: FirstRunOnboardingMarker = {
		version: 1,
		firstRunOnboardingSeenAt: new Date().toISOString(),
		...(await readMarker()),
	}
	await platform.fs.createDir(appDataDir)
	await platform.fs.atomicWriteFile(
		`${appDataDir}/${appOnboardingMarkerFileName}`,
		JSON.stringify(marker, null, 2),
	)
}
