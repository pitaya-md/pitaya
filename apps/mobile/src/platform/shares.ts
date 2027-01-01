import type {
	NoteShareInfo,
	SharedNoteBundle,
	Shares,
	TemplateBundle,
	TemplateShareInput,
	TemplateShares,
} from "@pitaya/platform"

import type { NewTemplate, PublicNote } from "../../modules/pitaya-core"
import { activeServerUrl } from "./activeServer"
import { askCore } from "./core"

function toInfo(vaultId: string, note: PublicNote): NoteShareInfo {
	return { id: note.id, vaultId, filePath: note.path, link: note.link }
}

/** Someone else may have written the page, so nothing in it is sure. */
function readPage(page: string): SharedNoteBundle {
	const bundle = JSON.parse(page) as Partial<SharedNoteBundle> | null
	if (bundle?.v !== 1 || typeof bundle.markdown !== "string")
		throw new Error("Unsupported shared note")
	return {
		v: 1,
		title: String(bundle.title ?? ""),
		markdown: bundle.markdown,
		html: String(bundle.html ?? ""),
		attachments: Array.isArray(bundle.attachments) ? bundle.attachments : [],
		author: typeof bundle.author === "string" ? bundle.author : null,
	}
}

export const sharesApi = {
	list: async (vaultId) => {
		const notes = await askCore((core) => core.publicNotes(activeServerUrl(), vaultId))
		return notes.map((note) => toInfo(vaultId, note))
	},
	publish: async (vaultId, filePath, bundle) => {
		const page = JSON.stringify(bundle)
		return toInfo(
			vaultId,
			await askCore((core) => core.publishNote(activeServerUrl(), vaultId, filePath, page)),
		)
	},
	publishAgain: async ({ vaultId, id, filePath, link }, bundle) => {
		const page = JSON.stringify(bundle)
		const note = await askCore((core) =>
			core.publishNoteAgain(activeServerUrl(), vaultId, id, filePath, link, page),
		)
		return toInfo(vaultId, note)
	},
	revoke: (vaultId, shareId) =>
		askCore((core) => core.stopPublishing(activeServerUrl(), vaultId, shareId)),
	open: async (shareId, key) =>
		readPage(await askCore((core) => core.sharedPage(activeServerUrl(), shareId, key))),
} satisfies Shares

function toNewTemplate({ includeSamples, bundle, ...input }: TemplateShareInput): NewTemplate {
	return { ...input, includesSamples: includeSamples, content: JSON.stringify(bundle) }
}

function readTemplate(content: string): TemplateBundle {
	const raw = JSON.parse(content) as Partial<TemplateBundle> | null
	if (raw?.format !== 1 || !Array.isArray(raw.files)) throw new Error("Unsupported template")
	return {
		format: 1,
		kind: raw.kind === "database" ? "database" : "note",
		files: raw.files.flatMap((file) =>
			file && typeof file.path === "string" && typeof file.content === "string"
				? [{ path: file.path, content: file.content }]
				: [],
		),
	}
}

export const templateSharesApi = {
	listTeam: (vaultId) => askCore((core) => core.teamTemplates(activeServerUrl(), vaultId)),
	fetch: async (vaultId, templateId) =>
		readTemplate(
			await askCore((core) => core.teamTemplateContent(activeServerUrl(), vaultId, templateId)),
		),
	share: (vaultId, input) =>
		askCore((core) => core.shareTemplate(activeServerUrl(), vaultId, toNewTemplate(input))),
	update: (vaultId, templateId, input) =>
		askCore((core) =>
			core.changeSharedTemplate(activeServerUrl(), vaultId, templateId, toNewTemplate(input)),
		),
	listMarket: () => askCore((core) => core.publicTemplates(activeServerUrl())),
	open: async (slug) => {
		const { template, content } = await askCore((core) =>
			core.openPublicTemplate(activeServerUrl(), slug),
		)
		return { template, bundle: readTemplate(content) }
	},
} satisfies TemplateShares
