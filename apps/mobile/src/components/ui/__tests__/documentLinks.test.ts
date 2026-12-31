// @vitest-environment jsdom

import { afterEach, describe, expect, it, vi } from "vitest"

import { openLinksOutside } from "../documentLinks"

function click(html: string): { left: boolean; opened: string[] } {
	document.body.innerHTML = html
	const open = vi.fn(async (_url: string) => {})
	const stop = openLinksOutside(document, open)
	const event = new MouseEvent("click", { bubbles: true, cancelable: true })
	document.querySelector("[data-target]")?.dispatchEvent(event)
	stop()
	return { left: !event.defaultPrevented, opened: open.mock.calls.map(([url]) => url) }
}

describe("openLinksOutside", () => {
	afterEach(() => document.body.replaceChildren())

	it("opens web and mail links outside the page", () => {
		expect(click(`<a href="https://example.com"><b data-target>site</b></a>`)).toEqual({
			left: false,
			opened: ["https://example.com"],
		})
		expect(click(`<a data-target href="mailto:a@example.com">mail</a>`)).toEqual({
			left: false,
			opened: ["mailto:a@example.com"],
		})
	})

	it("never lets another address replace the page", () => {
		for (const href of ["notes/other.md", "//example.com", "file:///data", "intent://example"]) {
			expect(click(`<a data-target href="${href}">link</a>`)).toEqual({ left: false, opened: [] })
		}
	})

	it("keeps links to a part of the page", () => {
		expect(click(`<a data-target href="#part">part</a>`)).toEqual({ left: true, opened: [] })
	})
})
