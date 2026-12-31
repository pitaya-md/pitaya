const externalLinkPattern = /^(https?:|mailto:)/iu

/** Opens the links of a page outside it. The page can call the app, so no other address may load there. */
export function openLinksOutside(
	page: Document,
	open: (url: string) => Promise<unknown>,
): () => void {
	const handleClick = (event: MouseEvent) => {
		if (event.defaultPrevented || !(event.target instanceof Element)) return
		const link = event.target.closest("a")
		if (!link) return
		const href = link.getAttribute("href") ?? ""
		if (href.startsWith("#")) return
		event.preventDefault()
		if (externalLinkPattern.test(href)) void open(href)
	}
	page.addEventListener("click", handleClick)
	return () => page.removeEventListener("click", handleClick)
}
