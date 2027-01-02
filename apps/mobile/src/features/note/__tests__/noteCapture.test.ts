import { beforeEach, describe, expect, it, vi } from "vitest"

const PATH = "/vault/Untitled.md"
const CREATED = "---\ncreated: today\n---\n"

const note = vi.hoisted(() => ({
	changeUnderWay: null as (() => void) | null,
	deleteFile: vi.fn(async () => undefined),
	open: "",
	saved: "",
}))

vi.mock("@/notes/mutateNote", () => ({ mutateNote: async () => note.changeUnderWay?.() }))
vi.mock("@/notes/noteCache", () => ({ noteCache: { read: async () => note.open } }))
vi.mock("@/stores/editorStore", () => ({
	useEditorStore: { getState: () => ({ mode: "live-preview" }) },
}))
vi.mock("@/utils/reportAppError", () => ({ getErrorMessage: String, reportAppError: vi.fn() }))
vi.mock("@/stores/vaultStore", () => ({
	getVaultIndex: () => new Set(["/vault/Untitled.md"]),
	useVaultStore: {
		getState: () => ({
			createFile: async () => "/vault/Untitled.md",
			deleteFile: note.deleteFile,
		}),
	},
}))
vi.mock("@/platform", () => ({
	getPlatform: () => ({ fs: { readFile: async () => note.saved } }),
}))
vi.mock("@/features/feedback/useToast", () => ({ toast: vi.fn() }))
vi.mock("@/features/navigation/routes", () => ({ openNote: vi.fn() }))
vi.mock("@/utils/haptics", () => ({ triggerSelectionHaptic: vi.fn() }))

const { captureNote, discardUntouchedCapture } = await import("@/features/note/noteCapture")

describe("discardUntouchedCapture", () => {
	beforeEach(async () => {
		note.deleteFile.mockClear()
		note.changeUnderWay = null
		note.open = CREATED
		note.saved = CREATED
		await captureNote("/vault")
	})

	it("deletes a captured note that nobody wrote in, once", async () => {
		await discardUntouchedCapture(PATH)
		await discardUntouchedCapture(PATH)
		expect(note.deleteFile).toHaveBeenCalledExactlyOnceWith(PATH)
	})

	it("keeps a note with text that is not saved yet", async () => {
		note.open = `${CREATED}Milk`
		await discardUntouchedCapture(PATH)
		expect(note.deleteFile).not.toHaveBeenCalled()
	})

	it("keeps a note that changed on disk", async () => {
		note.saved = `${CREATED}Milk`
		await discardUntouchedCapture(PATH)
		expect(note.deleteFile).not.toHaveBeenCalled()
	})

	it("waits for a change under way", async () => {
		note.changeUnderWay = () => {
			note.open = `${CREATED}Milk`
		}
		await discardUntouchedCapture(PATH)
		expect(note.deleteFile).not.toHaveBeenCalled()
	})

	it("never deletes a note that was not captured", async () => {
		await discardUntouchedCapture("/vault/Welcome.md")
		expect(note.deleteFile).not.toHaveBeenCalled()
	})
})
