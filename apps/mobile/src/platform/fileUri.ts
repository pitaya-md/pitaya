import { resolveEntry } from "./pathResolver"

export async function resolveActualFileUri(path: string): Promise<string> {
	return (await resolveEntry(path)).entry.uri
}

/** The address of a file that the core names by its path. */
export function toFileUri(location: string): string {
	return `file://${location.split("/").map(encodeURIComponent).join("/")}`
}
