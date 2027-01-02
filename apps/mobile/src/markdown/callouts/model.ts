export interface ParsedCalloutMarker {
	type: string
	title: string
	fold: "expanded" | "collapsed" | null
	markerLength: number
}

export function normalizeCalloutName(value: string): string {
	return value
		.trim()
		.toLowerCase()
		.replace(/[^a-z0-9_-]+/g, "-")
}

export function formatCalloutLabel(type: string): string {
	return type
		.split(/[-_]/)
		.filter(Boolean)
		.map((part) => `${part.charAt(0).toUpperCase()}${part.slice(1)}`)
		.join(" ")
}

export function parseCalloutMarker(source: string): ParsedCalloutMarker | null {
	const markerMatch = source.match(/^(\s*>\s*\[!([a-zA-Z0-9_-]+)\]([+-])?(?:[ \t]+)?)(.*?)\s*$/)
	if (!markerMatch) return null

	return {
		type: normalizeCalloutName(markerMatch[2]),
		title: markerMatch[4]?.trim() ?? "",
		fold: markerMatch[3] === "+" ? "expanded" : markerMatch[3] === "-" ? "collapsed" : null,
		markerLength: markerMatch[1].length,
	}
}
