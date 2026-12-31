import { describe, expect, it } from "vitest"
import {
	formatSearchFilter,
	getActiveSearchWord,
	getSearchSuggestions,
	parseSearchQuery,
	tokenizeSearchQuery,
} from "./query"

describe("filters with spaces", () => {
	it("reads back the value that it wrote", () => {
		const raw = `${formatSearchFilter("path", "Work notes/2026")} tag:idea plan`
		expect(raw).toBe('path:"Work notes/2026" tag:idea plan')
		expect(parseSearchQuery(raw)).toEqual({
			files: [],
			paths: ["Work notes/2026"],
			tags: ["idea"],
			text: "plan",
		})
		expect(tokenizeSearchQuery(raw)[0]).toMatchObject({ key: "path", value: "Work notes/2026" })
	})

	it("completes a value whose quotes are still open", () => {
		expect(getActiveSearchWord('plan path:"Work no')).toBe('path:"Work no')
		expect(getActiveSearchWord('path:"Work notes" pl')).toBe("pl")
		const [suggestion] = getSearchSuggestions('path:"Work n', {
			folders: [{ noteCount: 2, path: "Work notes" }],
			recent: [],
			tags: [],
		})
		expect(suggestion?.insert).toBe('path:"Work notes" ')
	})
})
