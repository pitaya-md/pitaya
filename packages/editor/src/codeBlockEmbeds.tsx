import type { ReactNode } from "react"

export interface ParsedCodeBlockEmbed {
	language: string
	info: string
	content: string
	sourceFrom: number
	sourceTo: number
	contentFrom: number
	contentTo: number
	openingFenceFrom: number
	openingFenceTo: number
	closingFenceFrom: number | null
	closingFenceTo: number | null
	fence: string
	fenceChar: "`" | "~"
}

export interface CodeBlockEmbedRenderContext {
	block: ParsedCodeBlockEmbed
	content: string
	sourceFrom: number
	sourceTo: number
	filePath?: string
}

export interface CodeBlockEmbedLivePreview {
	title: string
	description?: string
	meta?: string
	icon?: string
	tone?: "default" | "error"
	className?: string
	signature?: string
	mount?: (container: HTMLElement) => undefined | (() => void)
}

export interface CodeBlockEmbedLivePreviewOpenContext extends CodeBlockEmbedRenderContext {
	event: MouseEvent
}

export interface CodeBlockEmbedDefinition {
	languages: readonly string[]
	render: (context: CodeBlockEmbedRenderContext) => ReactNode
	renderLivePreview?: (context: CodeBlockEmbedRenderContext) => CodeBlockEmbedLivePreview | null
	canOpenLivePreview?: (context: CodeBlockEmbedRenderContext) => boolean
	openLivePreview?: (context: CodeBlockEmbedLivePreviewOpenContext) => void
	livePreviewOpenLabel?: string
}

export function findCodeBlockEmbedDefinition(
	definitions: readonly CodeBlockEmbedDefinition[] | undefined,
	language: string,
): CodeBlockEmbedDefinition | null {
	if (!definitions?.length) return null
	const normalizedLanguage = language.toLowerCase()
	return (
		definitions.find((definition) =>
			definition.languages.some((candidate) => candidate.toLowerCase() === normalizedLanguage),
		) ?? null
	)
}
