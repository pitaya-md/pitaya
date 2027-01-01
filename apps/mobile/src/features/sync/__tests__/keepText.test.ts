import { afterEach, beforeEach, expect, it, vi } from "vitest"

const fs = vi.hoisted(() => ({ keepNoteVersion: vi.fn() }))
const clipboard = vi.hoisted(() => ({ writeText: vi.fn(async () => {}) }))
const tellTextSetAside = vi.hoisted(() => vi.fn())

vi.mock("@pitaya/platform", () => ({ getPlatform: () => ({ clipboard, fs }) }))
vi.mock("@pitaya/core", () => ({
	getNoteTitle: () => "Plan",
	noteCache: { tellTextSetAside },
}))

import { dismissToast, getToast, showToast } from "@/features/feedback/toastStore"
import { keepText } from "@/features/sync/keepText"

const NOTE = "/vault/Plan.md"

beforeEach(() => {
	vi.useFakeTimers()
	vi.spyOn(console, "error").mockImplementation(() => {})
	fs.keepNoteVersion.mockReset().mockRejectedValue(new Error("disk full"))
	tellTextSetAside.mockClear()
	dismissToast()
})
afterEach(() => vi.useRealTimers())

it("holds a text until the history takes it", async () => {
	keepText(NOTE, "mine")
	await vi.advanceTimersByTimeAsync(0)
	showToast("Link copied")
	await vi.advanceTimersByTimeAsync(20_000)
	expect(getToast()?.action?.label).toBe("Copy text")
	expect(tellTextSetAside).not.toHaveBeenCalled()

	fs.keepNoteVersion.mockResolvedValue(undefined)
	await vi.advanceTimersByTimeAsync(5000)
	expect(fs.keepNoteVersion).toHaveBeenLastCalledWith(NOTE, "mine", "external")
	expect(tellTextSetAside).toHaveBeenCalledExactlyOnceWith(NOTE)
	expect(getToast()).toBeNull()
})

it("lets go of a text that the person copied", async () => {
	keepText(NOTE, "mine")
	await vi.advanceTimersByTimeAsync(0)
	getToast()?.action?.onPress()
	dismissToast()
	await vi.advanceTimersByTimeAsync(20_000)
	expect(clipboard.writeText).toHaveBeenCalledWith("mine")
	expect(fs.keepNoteVersion).toHaveBeenCalledOnce()
	expect(getToast()).toBeNull()
})
