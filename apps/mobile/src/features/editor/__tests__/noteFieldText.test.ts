import { describe, expect, it } from "vitest"

import { createNoteFieldText } from "@/features/editor/noteFieldText"

const PATH = "/vault/Note.md"
const OTHER = "/vault/Other.md"

/** A field and a note that refuse what was made from a text that they no longer have. */
function openApp(text: string) {
	const log: string[] = []
	const field = {
		text: "",
		version: 0,
		typedVersion: 0,
		mayWrite: true,
		leavesStamps: false,
		beforeClose: () => {},
		async open(_name: string, text: string) {
			Object.assign(field, { text, version: 0, typedVersion: 0 })
		},
		async close(version: number | null) {
			field.beforeClose()
			const isClosed = version === null || version === field.version
			if (isClosed && version !== null) log.push(`closed with ${field.text}`)
			return isClosed
		},
		async catchUp() {},
		async rename() {},
		async noteIsSaved(number: number) {
			log.push(`told ${number}`)
		},
		read: async () => ({ ...field, start: 0, cursor: field.text.length }),
		async reload(text: string, version: number) {
			if (version !== field.version) return null
			Object.assign(field, { text, version: version + 1 })
			return field.version
		},
	}
	const note = { text, revision: 1, refuses: false, setsNewRevision: true, beforeCommit: () => {} }
	const problems: unknown[] = []
	const paths: string[] = []
	const sync = createNoteFieldText({
		field: () => field,
		share: async () => {},
		canEdit: () => true,
		latest: (filePath) => (filePath === OTHER ? null : snapshot(filePath)),
		async save() {
			log.push(`saved ${note.text}`)
		},
		onClosed: () => {},
		async commit(path, text, { baseRevision, persist, prepare }) {
			note.beforeCommit()
			if (!paths.includes(path)) paths.push(path)
			if (note.refuses) throw new Error("refused")
			log.push(`commit ${JSON.stringify({ persist, prepare })}`)
			note.text = baseRevision === note.revision ? text : `${text}+${note.text}`
			if (!note.setsNewRevision) return note.revision
			note.revision += 1
			show()
			return note.revision
		},
		onCursor: () => {},
		onSettled: (error) => problems.push(error),
	})
	function snapshot(filePath = PATH) {
		const projection = { meta: {}, frontmatterError: null } as never
		return { filePath, projection, text: note.text, textRevision: note.revision }
	}
	const show = (filePath = PATH) => sync.show(snapshot(filePath))
	function write(text: string) {
		field.text += text
		field.version += 1
	}
	function typeUnseen(text: string) {
		write(text)
		field.typedVersion = field.version
	}
	function type(text: string) {
		typeUnseen(text)
		sync.markEdited(true)
	}
	function changeOutside(text: string) {
		note.text = text
		note.revision += 1
		return show()
	}
	return { changeOutside, field, log, note, paths, problems, snapshot, show, sync, type, typeUnseen, write }
}

describe("createNoteFieldText", () => {
	it("gives the note what was typed before it shows a newer text", async () => {
		const app = openApp("one")
		await app.show()
		app.type("!")
		await app.changeOutside("two")
		expect(app.field.text).toBe("one!")
		await app.sync.flush()
		expect(app.note.text).toBe("one!+two")
		expect(app.field.text).toBe("one!+two")
	})

	it("opens with what another screen wrote after the note was last shown here", async () => {
		const app = openApp("one")
		const shown = app.show()
		app.note.text = "one from there"
		app.note.revision += 1
		await shown
		expect(app.field.text).toBe("one from there")
	})

	it("does not go back to an older text when the note shows again", async () => {
		const app = openApp("one")
		await app.show()
		const older = app.snapshot()
		app.note.setsNewRevision = false
		app.type("!")
		await app.sync.flush()
		await app.sync.show(older)
		expect(app.field.text).toBe("one!")
	})

	it("goes on with the text and the version after a rename", async () => {
		const app = openApp("one")
		await app.show()
		app.type("a")
		await app.sync.rename(PATH, "/vault/Renamed.md")
		app.type("b")
		await app.sync.close("/vault/Renamed.md")
		expect(app.note.text).toBe("oneab")
		expect(app.paths).toEqual(["/vault/Renamed.md"])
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
		expect(app.note.text).toBe("oneab")
		expect(app.field.text).toBe("oneab")
	})

	it("has the last key when the note closes or gives way before the field tells of it", async () => {
		const app = openApp("one")
		await app.show()
		app.typeUnseen("a")
		await app.show(OTHER)
		expect(app.note.text).toBe("onea")

		await app.show()
		app.typeUnseen("b")
		await app.sync.close(PATH)
		expect(app.note.text).toBe("oneab")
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
		expect(app.note.text).toBe("two?")
	})

	it("saves only what this device may or has to write", async () => {
		const app = openApp("one")
		await app.show()
		app.write("a")
		await app.sync.flush()
		app.field.mayWrite = false
		app.write("b")
		await app.sync.flush()
		app.typeUnseen("c")
		await app.sync.flush()
		expect(app.log).toEqual([
			'commit {"persist":true,"prepare":false}',
			'commit {"persist":false,"prepare":false}',
			'commit {"persist":true,"prepare":true}',
		])
	})

	it("has the text in the file before another device looks after it", async () => {
		const app = openApp("one")
		await app.show()
		app.typeUnseen("a")
		await app.sync.saveFor(7)
		expect(app.log.slice(-2)).toEqual(["saved onea", "told 7"])

		app.field.beforeClose = () => {
			app.field.beforeClose = () => {}
			app.write("b")
		}
		await app.sync.close(PATH)
		expect(app.log.slice(-2)).toEqual(["saved oneab", "closed with oneab"])
	})
})
