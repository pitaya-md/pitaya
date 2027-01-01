import { isMap, isSeq, parseDocument } from "yaml"
import { partialRecord, reportMissing } from "../missing"
import type { Editor } from "./editor"
import { frontmatterText, getFrontMatterInfo, parseYaml } from "./frontmatter"

function asList(value: unknown): unknown[] {
	return Array.isArray(value) ? value : value === null || value === "" ? [] : [value]
}

/** Lists keep what they have and grow. Any other value gives way to one that is not empty. */
function mergeProperties(source: string, added: Record<string, unknown>): string {
	const document = parseDocument(source)
	const [error] = document.errors
	if (error) throw error
	if (!isMap(document.contents)) document.contents = document.createNode({}) as never
	for (const [name, value] of Object.entries(added)) {
		const node = document.get(name, true)
		const current = document.has(name) ? document.toJS()[name] : null
		if (Array.isArray(value) || Array.isArray(current)) {
			const missing = asList(value).filter((item) => !asList(current).includes(item))
			if (isSeq(node)) for (const item of missing) node.add(document.createNode(item))
			else document.set(name, [...asList(current), ...missing])
		} else if (!document.has(name) || (value !== null && value !== "")) {
			document.set(name, value)
		}
	}
	return document.toString({ lineWidth: 0 })
}

/** Undocumented. The host draws the properties, and this reads and writes them in its editor. */
export function createMetadataEditor(editor: Editor): object {
	return partialRecord("MarkdownView.metadataEditor", {
		get properties(): { key: string; value: unknown }[] {
			const { frontmatter } = getFrontMatterInfo(editor.getValue())
			return Object.entries(parseYaml(frontmatter) ?? {}).map(([key, value]) => ({ key, value }))
		},
		insertProperties(properties: Record<string, unknown>): void {
			const { frontmatter, contentStart } = getFrontMatterInfo(editor.getValue())
			editor.replaceRange(
				frontmatterText(mergeProperties(frontmatter, properties)),
				editor.offsetToPos(0),
				editor.offsetToPos(contentStart),
			)
		},
		focusValue: () => reportMissing("MarkdownView.metadataEditor.focusValue"),
	})
}
