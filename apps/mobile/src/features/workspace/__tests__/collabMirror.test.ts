import { afterEach, beforeEach, expect, test, vi } from "vitest"
import * as Y from "yjs"

import { createCollabMirror } from "@/features/workspace/collabMirror"
import type { CollabBridgeMessage } from "@/features/workspace/workspaceProtocol"
import { fromBase64, toBase64 } from "@/platform/base64"

const filePath = "/vault/Note.md"
const encode = toBase64

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

test("the words of another wait while the person types, and nobody loses text", () => {
	const phone = new Y.Doc()
	phone.getText("body").insert(0, "note")
	const keyboard = new EventTarget()
	const mirror = createCollabMirror((message: CollabBridgeMessage) => {
		if (message.kind === "update") {
			Y.applyUpdate(phone, fromBase64(message.update), "page")
		}
	}, keyboard)
	mirror.receive({
		kind: "attach",
		filePath,
		update: encode(Y.encodeStateAsUpdate(phone)),
		peers: null,
		canWrite: true,
		user: { name: "You", color: "#000000", colorLight: "#00000033" },
	})
	phone.on("update", (update: Uint8Array, origin: unknown) => {
		if (origin !== "page") mirror.receive({ kind: "update", filePath, update: encode(update) })
	})
	const page = mirror.getState()?.binding.text
	if (!page) throw new Error("no live note")

	keyboard.dispatchEvent(new Event("compositionstart"))
	page.insert(page.length, " wo")
	phone.getText("body").insert(0, "first ")
	vi.advanceTimersByTime(2000)
	expect(page.toString()).toBe("note wo")

	keyboard.dispatchEvent(new Event("beforeinput"))
	page.insert(page.length, "rd")
	keyboard.dispatchEvent(new Event("compositionend"))
	phone.getText("body").insert(0, "very ")
	vi.advanceTimersByTime(600)
	expect(page.toString()).toBe("very first note word")
	expect(phone.getText("body").toString()).toBe("very first note word")

	phone.getText("body").insert(0, "the ")
	expect(page.toString()).toBe("the very first note word")
	mirror.dispose()
})
