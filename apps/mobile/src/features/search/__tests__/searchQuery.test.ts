import { describe, expect, it } from "vitest"

import {
	buildRawQuery,
	getActiveWord,
	parseQueryState,
	type SearchQueryState,
	toCoreQuery,
} from "@/features/search/searchQuery"

const QUERY: SearchQueryState = {
	filters: [
		{ key: "path", value: "Work notes/2026" },
		{ key: "tag", value: "idea" },
	],
	text: "plan",
}

describe("filters with spaces", () => {
	it("reads back the query that it wrote", () => {
		const raw = buildRawQuery(QUERY)
		expect(raw).toBe('path:"Work notes/2026" tag:idea plan')
		expect(parseQueryState(raw)).toEqual(QUERY)
	})

	it("asks the core for a whole folder", () => {
		expect(toCoreQuery(QUERY)).toBe('path:"Work notes/2026/" tag:idea plan')
	})

	it("finds a value whose quotes are still open", () => {
		expect(getActiveWord('plan path:"Work no')).toBe('path:"Work no')
		expect(getActiveWord('path:"Work notes" pl')).toBe("pl")
	})
})
