import type { Element } from "../dom/element"
import { createHtml } from "../dom/extensions"
import type { App } from "./app"
import { getLinkpath } from "./paths"
import type { TFile } from "./vault"

const pictures = new Set(["avif", "bmp", "gif", "jpeg", "jpg", "png", "svg", "webp"])
const size = /^(?:(.*)\|)?\s*(\d+)(?:x(\d+))?\s*$/s

function showPicture(image: Element, app: App, file: TFile, label: string): void {
	const [, text = "", width, height] = size.exec(label) ?? []
	image.setAttribute("src", app.vault.getResourcePath(file))
	image.setAttribute("alt", width ? text || file.name : label)
	if (width) image.setAttribute("width", width)
	if (height) image.setAttribute("height", height)
}

function decoded(address: string): string {
	try {
		return decodeURIComponent(address)
	} catch {
		return address
	}
}

/** Gives the HTML of a note the pictures of the vault that it names, and links to other embeds. */
export function showNoteEmbeds(app: App, content: Element, sourcePath: string): void {
	const find = (target: string) =>
		app.metadataCache.getFirstLinkpathDest(getLinkpath(target), sourcePath)
	for (const image of content.querySelectorAll("img[src]")) {
		const address = image.getAttribute("src") ?? ""
		if (/^[a-z][a-z\d+.-]*:/i.test(address)) continue
		const file = find(decoded(address))
		if (file) showPicture(image, app, file, image.getAttribute("alt") ?? "")
	}
	for (const embed of content.querySelectorAll("span.internal-embed")) {
		const target = embed.getAttribute("src") ?? ""
		const file = find(target)
		if (file && pictures.has(file.extension.toLowerCase())) {
			const image = createHtml("img") as Element
			showPicture(image, app, file, embed.getAttribute("alt") ?? "")
			embed.classList.add("media-embed", "image-embed", "is-loaded")
			embed.replaceChildren(image)
			continue
		}
		const link = createHtml("a", { cls: "internal-link", text: target }) as Element
		link.setAttribute("data-href", target)
		link.setAttribute("href", target)
		embed.replaceChildren(link)
	}
}
