import { describe, expect, it } from "vitest"
import {
	Awareness,
	applyAwarenessUpdate,
	encodeAwarenessUpdate,
	removeAwarenessStates,
} from "y-protocols/awareness"
import * as Y from "yjs"
import { CollabNoteDocument, type CollabNoteParts } from "./document"
import { encodeBase64 } from "./wire/frames"

const FIXTURES = "../../../fixtures/sync"

const decodeBase64 = (text: string) =>
	Uint8Array.from(atob(text), (character) => character.charCodeAt(0))

const NOTES: CollabNoteParts[] = [
	{ frontmatter: "", body: "# Note\n" },
	{ frontmatter: "---\ntags: [a]\n---\n", body: "ção 🔋\n" },
	{ frontmatter: "---\r\na: 1\r\n---\r\n", body: "" },
	{ frontmatter: "", body: "---\nnot closed\n" },
]

function documentWithClient(clientID: number): CollabNoteDocument {
	const note = new CollabNoteDocument()
	note.awareness.destroy()
	note.doc.clientID = clientID
	return note
}

describe("live note fixtures", () => {
	it("produces the updates that the Rust client reads", async () => {
		const seeds = NOTES.map((parts) => {
			const note = documentWithClient(1)
			note.seed(parts)
			return {
				text: parts.frontmatter + parts.body,
				update: encodeBase64(Y.encodeStateAsUpdate(note.doc)),
			}
		})

		const note = documentWithClient(4_000_000_000)
		const updates: string[] = []
		note.doc.on("update", (update: Uint8Array) => updates.push(encodeBase64(update)))
		note.seed({ frontmatter: "---\ntags: [a]\n---\n", body: "# Nota 🔋\n\nconteúdo\n" })
		note.body.insert(2, "🔋 ção ")
		note.frontmatter.insert(11, "b, ")
		note.body.delete(0, 2)
		const { frontmatter, body } = note.readParts()

		const awareness = new Awareness(note.doc)
		const start = body.indexOf("conteúdo")
		awareness.setLocalState({
			user: { id: "user-1", name: "Ana" },
			session: "other",
			canWrite: true,
			fileSync: true,
			cursor: {
				anchor: Y.createRelativePositionFromTypeIndex(note.body, start),
				head: Y.createRelativePositionFromTypeIndex(note.body, body.length),
			},
		})
		const presence = encodeBase64(encodeAwarenessUpdate(awareness, [note.doc.clientID]))
		awareness.destroy()

		await expect(
			`${JSON.stringify(
				{
					seeds,
					updates,
					text: frontmatter + body,
					presence,
					selected: body.slice(start),
				},
				null,
				"\t",
			)}\n`,
		).toMatchFileSnapshot(`${FIXTURES}/typescript/live.json`)
	})

	it("reads the changes and the cursor of the Rust client", async () => {
		const { default: rust } = (await import(
			/* @vite-ignore */ new URL(`${FIXTURES}/rust-live.json`, import.meta.url).href
		)) as {
			default: {
				text: string
				updates: string[]
				presence: string
				anchorInBody: number
				headInBody: number
			}
		}
		const note = new CollabNoteDocument()
		for (const update of rust.updates) Y.applyUpdate(note.doc, decodeBase64(update))
		const { frontmatter, body } = note.readParts()
		expect(frontmatter + body).toBe(rust.text)

		applyAwarenessUpdate(note.awareness, decodeBase64(rust.presence), "test")
		const others = [...note.awareness.getStates()].filter(([id]) => id !== note.doc.clientID)
		const [client, state] = others[0] ?? []
		const places = [state?.cursor.anchor, state?.cursor.head].map((place) =>
			Y.createAbsolutePositionFromRelativePosition(place, note.doc),
		)
		expect(state?.user).toEqual({
			id: "user-1",
			name: "Ana",
			avatarUrl: null,
			color: expect.stringMatching(/^#[0-9a-f]{6}$/),
			colorLight: `${state?.user.color}33`,
		})
		expect(places.map((place) => place?.type)).toEqual([note.body, note.body])
		expect(places.map((place) => place?.index)).toEqual([rust.anchorInBody, rust.headInBody])
		removeAwarenessStates(note.awareness, [client ?? 0], "test")
		note.destroy()
	})
})
