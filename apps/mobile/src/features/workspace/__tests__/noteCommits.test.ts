import { describe, expect, it, vi } from "vitest"

import { createNoteCommits } from "@/features/workspace/noteCommits"

const commit = { body: "Milk", filePath: "/vault/Untitled.md", revision: 1 }

describe("createNoteCommits", () => {
	it("finishes when the last text was accepted", async () => {
		const send = vi.fn(async () => 1)
		const commits = createNoteCommits(send, vi.fn())
		commits.hold(commit)
		await expect(commits.finish(commit.filePath)).resolves.toBeUndefined()
		expect(send).toHaveBeenCalledExactlyOnceWith(commit)
	})

	it("fails when the last text was refused", async () => {
		const commits = createNoteCommits(() => Promise.reject(new Error("stale")), vi.fn())
		commits.hold(commit)
		await expect(commits.finish(commit.filePath)).rejects.toThrow()
	})

	it("fails for a commit that was already on its way", async () => {
		let refuse: (error: Error) => void = () => undefined
		const sent = new Promise<number>((_, reject) => {
			refuse = reject
		})
		const commits = createNoteCommits(() => sent, vi.fn())
		commits.hold(commit)
		void commits.flush()
		const finished = commits.finish(commit.filePath)
		refuse(new Error("stale"))
		await expect(finished).rejects.toThrow()
	})

	it("forgets a refusal once a later text was accepted", async () => {
		const send = vi.fn().mockRejectedValueOnce(new Error("stale")).mockResolvedValue(2)
		const commits = createNoteCommits(send, vi.fn())
		commits.hold(commit)
		await commits.flush()
		commits.hold({ ...commit, revision: 2 })
		await expect(commits.finish(commit.filePath)).resolves.toBeUndefined()
	})

	it("knows when the app has all the text and in which revision", async () => {
		const commits = createNoteCommits(async () => 3, vi.fn())
		commits.hold(commit)
		const sent = commits.flush()
		expect(commits.hasText()).toBe(true)
		await sent
		expect(commits.hasText()).toBe(false)
		expect(commits.acceptedRevision(commit.filePath)).toBe(3)
		commits.startOver(commit.filePath)
		expect(commits.acceptedRevision(commit.filePath)).toBe(0)
	})
})
