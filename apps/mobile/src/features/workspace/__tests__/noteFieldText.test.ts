import { describe, expect, it } from "vitest"

import { createNoteFieldText } from "@/features/workspace/noteFieldText"

const PATH = "/vault/Note.md"

/** A field and a note that refuse what was made from a text that they no longer have. */
function openApp(body: string) {
	const field = {
		text: "",
		version: 0,
		async open(_name: string, text: string) {
			Object.assign(field, { text, version: 0 })
		},
		async close() {},
		read: async () => ({ text: field.text, version: field.version, cursor: field.text.length }),
		async reload(text: string, version: number) {
			if (version !== field.version) return null
			Object.assign(field, { text, version: version + 1 })
			return field.version
		},
	}
	const note = { body, revision: 1, refuses: false, beforeCommit: () => {} }
	const problems: unknown[] = []
	const sync = createNoteFieldText({
		field: () => field,
		async commit(_path, text, revision) {
			note.beforeCommit()
			if (note.refuses) throw new Error("refused")
			note.body = revision === note.revision ? text : `${text}+${note.body}`
			note.revision += 1
			show()
			return note.revision
		},
		onCursor: () => {},
		onSettled: (error) => problems.push(error),
	})
	function show(filePath = PATH) {
		const document = { filePath, frontmatterError: null, frontmatterMeta: {} }
		return sync.show({ ...document, body: note.body, revision: note.revision })
	}
	function typeUnseen(text: string) {
		field.text += text
		field.version += 1
	}
	function type(text: string) {
		typeUnseen(text)
		sync.markEdited()
	}
	function changeOutside(text: string) {
		note.body = text
		note.revision += 1
		return show()
	}
	return { changeOutside, field, note, problems, show, sync, type, typeUnseen }
}

describe("createNoteFieldText", () => {
	it("gives the note what was typed before it shows a newer text", async () => {
		const app = openApp("one")
		await app.show()
		app.type("!")
		await app.changeOutside("two")
		expect(app.field.text).toBe("one!")
		await app.sync.flush()
		expect(app.note.body).toBe("one!+two")
		expect(app.field.text).toBe("one!+two")
	})

	it("keeps what is typed while a commit is on its way", async () => {
		const app = openApp("one")
		await app.show()
		app.type("a")
		app.note.beforeCommit = () => {
			app.note.beforeCommit = () => {}
			app.type("b")
		}
		await app.sync.flush()
		await app.sync.flush()
		expect(app.note.body).toBe("oneab")
		expect(app.field.text).toBe("oneab")
	})

	it("has the last key when the note closes or gives way before the field tells of it", async () => {
		const app = openApp("one")
		await app.show()
		app.typeUnseen("a")
		await app.show("/vault/Other.md")
		expect(app.note.body).toBe("onea")

		await app.show()
		app.typeUnseen("b")
		await app.sync.close(PATH)
		expect(app.note.body).toBe("oneab")
	})

	it("leaves a refused text in the field, tries it again, and says when it is lost", async () => {
		const app = openApp("one")
		await app.show()
		app.note.refuses = true
		app.type("!")
		await app.changeOutside("two")
		expect(app.field.text).toBe("one!")
		await expect(app.sync.close(PATH)).rejects.toThrow("not saved")

		await app.show()
		app.type("?")
		await app.sync.flush()
		app.note.refuses = false
		await app.sync.close(PATH)
		expect(app.note.body).toBe("two?")
	})
})
