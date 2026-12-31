import { describe, expect, it } from "vitest"
import { utf8Decode, utf8Encode } from "../bytes"
import { attemptAutoMerge } from "../conflict"
import { hasConflictMarkers, mergeJson, mergeMarkdown, takeConflictSide } from "../merge"
import { createRandom, type Random } from "./random"

const ancestor = "# Title\n\nfirst\nsecond\nthird\n"

describe("mergeMarkdown", () => {
	it("merges edits on different lines without conflicts", () => {
		const local = "# Title\n\nfirst local\nsecond\nthird\n"
		const remote = "# Title\n\nfirst\nsecond\nthird remote\n"

		expect(mergeMarkdown(ancestor, local, remote)).toEqual({
			kind: "clean",
			content: "# Title\n\nfirst local\nsecond\nthird remote\n",
		})
	})

	it("keeps both sides inside markers when the same line changes differently", () => {
		const local = "# Title\n\nfirst\nsecond local\nthird\n"
		const remote = "# Title\n\nfirst\nsecond remote\nthird\n"

		const result = mergeMarkdown(ancestor, local, remote)

		expect(result.kind).toBe("conflicts")
		expect(hasConflictMarkers(result.content)).toBe(true)
		expect(takeConflictSide(result.content, "local")).toBe(local)
		expect(takeConflictSide(result.content, "remote")).toBe(remote)
	})

	it("accepts identical concurrent edits as clean", () => {
		const edited = "# Title\n\nfirst\nsame edit\nthird\n"

		expect(mergeMarkdown(ancestor, edited, edited)).toEqual({ kind: "clean", content: edited })
	})

	it("does not lose a remote edit when local deleted a different line", () => {
		const local = "# Title\n\nsecond\nthird\n"
		const remote = "# Title\n\nfirst\nsecond\nthird edited\n"

		expect(mergeMarkdown(ancestor, local, remote)).toEqual({
			kind: "clean",
			content: "# Title\n\nsecond\nthird edited\n",
		})
	})

	it("conflicts when one side deletes a line the other side edited", () => {
		const local = "# Title\n\nfirst\nthird\n"
		const remote = "# Title\n\nfirst\nsecond edited\nthird\n"

		const result = mergeMarkdown(ancestor, local, remote)

		expect(result.kind).toBe("conflicts")
		expect(takeConflictSide(result.content, "remote")).toBe(remote)
	})
})

describe("mergeMarkdown at the end of a note", () => {
	it("keeps apart a last line without a line break and what the other side appended", () => {
		expect(mergeMarkdown("a\nb\n", "a\nx", "a\nb\nc\n")).toEqual({
			kind: "clean",
			content: "a\nx\nc\n",
		})
	})
})

describe("mergeMarkdown on lines named like object properties", () => {
	it("treats them as ordinary text", () => {
		expect(mergeMarkdown("a\nhasOwnProperty", "b\nhasOwnProperty", "a\nhasOwnProperty\nc")).toEqual(
			{ kind: "clean", content: "b\nhasOwnProperty\nc" },
		)
		expect(mergeMarkdown("a\nb\n__proto__", "x\nb\n__proto__", "a\nb\ny\n__proto__")).toEqual({
			kind: "clean",
			content: "x\nb\ny\n__proto__",
		})
	})
})

describe("mergeMarkdown on long notes", () => {
	const numbered = (count: number, edited: number) =>
		Array.from({ length: count }, (_, line) =>
			line === edited ? `line ${line} edited\n` : `line ${line}\n`,
		).join("")

	it("does not duplicate lines past the numbers diff-match-patch could give them", () => {
		const { kind, content } = mergeMarkdown(
			numbered(50_000, -1),
			numbered(50_000, 10),
			numbered(50_000, 45_000),
		)

		expect(kind).toBe("clean")
		expect(content.split("\n").length - 1).toBe(50_000)
		expect(content).toContain("line 10 edited\n")
		expect(content).toContain("line 45000 edited\n")
	})
})

const LINES = ["", "", "a", "b", "c", "# Title", "- item", "ção 🔋"]

function editedLines(random: Random, base: readonly string[], side: string): string[] {
	const lines = [...base]
	for (let count = random.below(5); count > 0; count -= 1) {
		const at = random.below(lines.length + 1)
		const added = random.chance(0.7) ? `${side} ${count}` : random.pick(LINES)
		if (random.chance(0.4)) lines.splice(at, 1 + random.below(3))
		else lines.splice(at, random.below(2), added)
	}
	return lines
}

describe("random three-way merges", () => {
	it("keep every line that only one side added", () => {
		const random = createRandom(1)
		const text = (lines: readonly string[]) =>
			lines.join("\n") + (lines.length > 0 && random.chance(0.7) ? "\n" : "")
		for (let round = 0; round < 20_000; round += 1) {
			const base = Array.from({ length: random.below(10) }, () => random.pick(LINES))
			const local = editedLines(random, base, "local")
			const remote = editedLines(random, base, "remote")
			const texts = [text(base), text(local), text(remote)] as const
			const merged = new Set(mergeMarkdown(...texts).content.split("\n"))
			const added = [...local, ...remote].filter((line) => /^(local|remote) /.test(line))

			expect(
				added.filter((line) => !merged.has(line)),
				JSON.stringify(texts),
			).toEqual([])
		}
	})
})

describe("mergeJson", () => {
	it("merges independent keys and lets remote win on the same key", () => {
		const base = JSON.stringify({ theme: "dark", font: 14, nested: { a: 1, b: 1 } })
		const local = JSON.stringify({ theme: "dark", font: 16, nested: { a: 2, b: 1 } })
		const remote = JSON.stringify({ theme: "light", font: 18, nested: { a: 1, b: 3 } })

		expect(JSON.parse(mergeJson(base, local, remote).content)).toEqual({
			theme: "light",
			font: 18,
			nested: { a: 2, b: 3 },
		})
	})

	const merged = (base: unknown, local: unknown, remote: unknown) => {
		const [ancestorText, localText, remoteText] = [base, local, remote].map((value) =>
			JSON.stringify(value),
		) as [string, string, string]
		return JSON.parse(mergeJson(ancestorText, localText, remoteText).content)
	}

	it("removes a key that one side deleted and the other left alone", () => {
		expect(merged({ a: 1, b: 1 }, { b: 1 }, { a: 1, b: 2 })).toEqual({ b: 2 })
		expect(merged({ a: 1, b: 1 }, { a: 1, b: 2 }, { b: 1 })).toEqual({ b: 2 })
		expect(merged({ a: 1, b: 1, c: 1 }, { b: 2, c: 1 }, { b: 1, c: 2 })).toEqual({ b: 2, c: 2 })
	})

	it("keeps a value that one side changed and the other deleted", () => {
		expect(merged({ a: 1, b: 1 }, { b: 2 }, { a: 2, b: 1 })).toEqual({ a: 2, b: 2 })
		expect(merged({ a: 1, b: 1 }, { a: 2, b: 1 }, { b: 2 })).toEqual({ a: 2, b: 2 })
	})

	it("treats keys named like object properties as ordinary keys", () => {
		expect(mergeJson('{"b":0}', '{"b":0,"__proto__":1}', '{"b":1}').content).toBe(
			'{\n  "b": 1,\n  "__proto__": 1\n}\n',
		)
		expect(merged({ b: 0 }, { b: 0, constructor: 1 }, { b: 1, toString: 2 })).toEqual({
			b: 1,
			constructor: 1,
			toString: 2,
		})
	})

	it("refuses values that JavaScript or Rust cannot write back unchanged", () => {
		const nested = (depth: number) => `${"[".repeat(depth)}${"]".repeat(depth)}`

		expect(() => mergeJson("{}", '{"a":1e999}', "{}")).toThrow(SyntaxError)
		expect(() => mergeJson("{}", '{"a":"\\ud800"}', "{}")).toThrow(SyntaxError)
		expect(() => mergeJson("1", "2", nested(128))).toThrow(SyntaxError)
		expect(mergeJson("1", "1", nested(127)).kind).toBe("clean")
	})

	it("does not take another order of the same keys for a change", () => {
		expect(merged({ a: { x: 1, y: 1 }, b: 1 }, { a: { y: 1, x: 1 }, b: 1 }, { b: 2 })).toEqual({
			b: 2,
		})
	})
})

describe("attemptAutoMerge", () => {
	const bytes = (text: string) => utf8Encode(text)

	it("returns a conflict with both sides when the ancestor is unknown", async () => {
		const result = await attemptAutoMerge("note.md", bytes("local\n"), bytes("remote\n"), () =>
			Promise.resolve(null),
		)

		expect(result.kind).toBe("conflict")
		const text = utf8Decode(result.content)
		expect(takeConflictSide(text, "local")).toBe("local\n")
		expect(takeConflictSide(text, "remote")).toBe("remote\n")
	})

	it("keeps local bytes for files that are not mergeable text", async () => {
		const local = new Uint8Array([1, 2, 3])

		const result = await attemptAutoMerge("image.png", local, new Uint8Array([4]), () =>
			Promise.resolve(new Uint8Array()),
		)

		expect(result).toEqual({ kind: "merged", content: local })
	})

	it("falls back to conflict markers when a config file is not valid json", async () => {
		const result = await attemptAutoMerge(
			".pitaya/settings.json",
			bytes("{ broken"),
			bytes('{"a":1}'),
			() => Promise.resolve(bytes("{}")),
		)

		expect(result.kind).toBe("conflict")
	})
})
