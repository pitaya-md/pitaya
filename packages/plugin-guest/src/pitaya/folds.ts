import type { PluginFoldProviderRegistration } from "@pitaya.md/api"
import type { FoundFolds } from "../host"

/** How long the lines of a note hold up the plugin before something else gets its turn. */
const turn = 50

/** The folds that a plugin declares. */
export class Folds {
	readonly #providers: readonly PluginFoldProviderRegistration[]
	readonly #report: (error: unknown) => void
	readonly #failed = new Set<string>()

	constructor(
		providers: readonly PluginFoldProviderRegistration[],
		report: (error: unknown) => void,
	) {
		this.#providers = [...providers].sort(
			(left, right) => (right.priority ?? 0) - (left.priority ?? 0),
		)
		this.#report = report
	}

	/** What is folded from the lines from `fromLine` on, until the time is up. Lines count from one. */
	find(filePath: string, text: string, fromLine: number): FoundFolds {
		const lines = text.split(/\r?\n/)
		const getLine = (line: number) => lines[line - 1] ?? null
		const folds: FoundFolds["folds"] = []
		const end = Date.now() + turn
		let line = fromLine
		do {
			const toLine = this.#foldAt({
				filePath,
				lineNumber: line,
				lineText: lines[line - 1] ?? "",
				lineCount: lines.length,
				getLine,
			})
			if (toLine !== null) folds.push([line, toLine])
			line++
		} while (line <= lines.length && Date.now() < end)
		return { folds, next: line <= lines.length ? line : null }
	}

	#foldAt(context: Parameters<PluginFoldProviderRegistration["getFoldRange"]>[0]): number | null {
		for (const provider of this.#providers) {
			try {
				const toLine = provider.getFoldRange(context)?.toLine
				if (
					Number.isInteger(toLine) &&
					Number(toLine) > context.lineNumber &&
					Number(toLine) <= context.lineCount
				) {
					return Number(toLine)
				}
			} catch (error) {
				if (this.#failed.has(provider.id)) continue
				this.#failed.add(provider.id)
				this.#report(error)
			}
		}
		return null
	}
}
