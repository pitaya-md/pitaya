import { describe, expect, it } from "vitest"

import { detectRendererFeatureFlags } from "@/markdown/features"
import { renderMarkdown } from "@/markdown/pipeline"

describe("callout rendering", () => {
	it("renders static callouts with rich content", async () => {
		const html = await renderMarkdown("> [!warning] **Custom title**\n>\n> Body with *emphasis*.")

		expect(html).toContain('<aside class="markdown-callout"')
		expect(html).toContain('data-callout="warning"')
		expect(html).toContain("<strong>Custom title</strong>")
		expect(html).toContain("<em>emphasis</em>")
	})

	it("renders expanded and collapsed callouts with explicit state", async () => {
		const expanded = await renderMarkdown("> [!tip]+\n> Visible")
		const collapsed = await renderMarkdown("> [!tip]-\n> Hidden")

		expect(expanded).toContain('<details class="markdown-callout is-collapsible"')
		expect(expanded).toContain('data-callout-fold="+"')
		expect(expanded).toContain(" open")
		expect(collapsed).toContain('class="markdown-callout is-collapsible is-collapsed"')
		expect(collapsed).toContain('data-callout-fold="-"')
		expect(collapsed).not.toContain(" open")
	})
})

describe("frontmatter", () => {
	it("strips frontmatter without rendering a duplicate properties card", async () => {
		const html = await renderMarkdown(`---
title: "A: structured value"
tags:
  - markdown
  - pitaya
---

Body`)

		expect(html).toBe("<p>Body</p>")
	})
})

describe("features and sanitization", () => {
	it("detects renderer feature flags ", () => {
		expect(
			detectRendererFeatureFlags("plain paragraph with a [link](https://example.com)"),
		).toEqual({
			hasCallouts: false,
			hasWikiLinks: false,
			hasTaskLists: false,
			hasCodeBlocks: false,
			hasTables: false,
			hasGfmSyntax: false,
			hasMath: false,
			hasInlineTags: false,
			hasHighlights: false,
		})
		expect(
			detectRendererFeatureFlags(
				"> [!tip]\n> [[Link]]\n\n- [x] Task\n\n```ts\nx\n```\n\n| A | B |\n| --- | --- |",
			),
		).toEqual({
			hasCallouts: true,
			hasWikiLinks: true,
			hasTaskLists: true,
			hasCodeBlocks: true,
			hasTables: true,
			hasGfmSyntax: false,
			hasMath: false,
			hasInlineTags: false,
			hasHighlights: false,
		})
	})

	it("renders GFM syntax only when the document needs it", async () => {
		const table = await renderMarkdown(
			"| A | B | C | D |\n| --- | ---: | --- | --- |\n| **bold** | [link](https://example.com) | [[Wiki 1]] | [[Target|Label]] |",
		)

		expect(table).toContain("<table>")
		expect(table).toContain("<strong>bold</strong>")
		expect(table).toContain('<td align="right">')
		expect(table).toContain('<a href="https://example.com">link</a>')
		expect(table).toContain('data-wiki-link="Wiki 1"')
		expect(table).toContain('data-wiki-link="Target"')
		expect(table).toContain(">Label</a>")
		expect(await renderMarkdown("~~removed~~")).toContain("<del>removed</del>")
		expect(await renderMarkdown("visit https://example.com")).toContain(
			'<a href="https://example.com">https://example.com</a>',
		)
		expect(await renderMarkdown("[link](https://example.com)")).toBe(
			'<p><a href="https://example.com">link</a></p>',
		)
	})

	it("sanitizes dangerous Markdown", async () => {
		const html = await renderMarkdown(
			'[link](javascript:alert(1)) ![image](data:text/html;base64,PHNjcmlwdD4=)\n\n<script>alert(1)</script>\n\n<a onclick="alert(1)">raw</a>',
		)
		expect(html).not.toContain("<script")
		expect(html).not.toContain("javascript:")
		expect(html).not.toContain("onclick")
		expect(html).not.toContain("data:text/html")
	})

	it("keeps internal task metadata through final sanitization", async () => {
		const html = await renderMarkdown("- [x] done")

		expect(html).toContain('data-task-item="checked"')
		expect(html).toMatch(/data-offset="\d+"/)
		expect(html).toContain('data-task-checkbox="true"')
	})
})

describe("math rendering", () => {
	it("renders guarded inline and block math delimiters", async () => {
		const html = await renderMarkdown("Inline $x^2$.\n\n$$\ny=x+1\n$$")

		expect(html).toContain('class="markdown-math-inline"')
		expect(html).toContain('class="markdown-math-block"')
		expect(html).toContain('<annotation encoding="application/x-tex">x^2</annotation>')
		expect(html).toContain('<annotation encoding="application/x-tex">y=x+1</annotation>')
	})

	it("renders backslash inline and block math delimiters", async () => {
		const html = await renderMarkdown("Inline \\(x^2\\).\n\n\\[\ny=x\n\\]")

		expect(html).toContain('class="markdown-math-inline"')
		expect(html).toContain('class="markdown-math-block"')
		expect(html).toContain('<annotation encoding="application/x-tex">x^2</annotation>')
		expect(html).toContain('<annotation encoding="application/x-tex">y=x</annotation>')
	})

	it("does not treat money as inline math", async () => {
		const html = await renderMarkdown("Price is $20 and $30 today.")

		expect(html).toBe("<p>Price is $20 and $30 today.</p>")
		expect(detectRendererFeatureFlags("Price is $20 and $30 today.").hasMath).toBe(false)
	})

	it("keeps formula errors local", async () => {
		const html = await renderMarkdown("Broken $\\frac{1$ after.")

		expect(html).toContain("katex-error")
		expect(html).toContain("after")
	})

	it("keeps the styles that formulas need", async () => {
		expect(await renderMarkdown("$x^2$")).toContain('style="height:')
	})
})
