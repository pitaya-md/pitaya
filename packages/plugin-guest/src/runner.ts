import type { MarkdownSemanticSurface } from "@pitaya.md/api"
import type { EncodedProperty, FoundFolds, HostMessage, TextReplacement } from "./host"
import type { RenderedSection, SectionToRender } from "./obsidian/sections"

/** What a plugin flavour does with the lifecycle. The boot code owns everything around it. */
export interface PluginRunner {
	load(exports: unknown): Promise<void>
	enable(): Promise<void>
	openSettings(): Promise<unknown>
	closeSettings(): void
	disable(): Promise<void>
	setSetting(key: string, value: unknown): Promise<void>
	openView(viewType: string, state: Record<string, unknown>): Promise<string>
	renderSection(section: SectionToRender): Promise<RenderedSection>
	releaseSection(id: number): void
	suggest(path: string): Promise<unknown>
	chooseSuggestion(index: number, from: number, to: number): void
	fileMenu(path: string): unknown
	editorMenu(path: string): unknown
	closeMenu(id: number, chosen: number | null): void
	runCommand(id: string, payload: unknown): unknown
	/** The commands that do nothing right now. */
	unavailableCommands(): string[]
	/** What the plugin shows in place of parts of each text. */
	replaceTexts(texts: readonly string[], surface: MarkdownSemanticSurface): TextReplacement[][]
	/** What the plugin folds in a text, from a line on. */
	findFolds(path: string, text: string, fromLine: number): FoundFolds
	/** Checks a value for a property of a type that the plugin declares. */
	encodeProperty(type: string, value: unknown): EncodedProperty
	receive(message: HostMessage): void
}
