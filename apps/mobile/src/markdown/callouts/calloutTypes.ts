import { formatCalloutLabel, normalizeCalloutName } from "./model"

interface CalloutTypeDefinition {
	type: string
	aliases: string[]
	label: string
	icon: string
}

const calloutTypes: CalloutTypeDefinition[] = [
	{ type: "note", aliases: [], label: "Note", icon: "pencil" },
	{ type: "abstract", aliases: ["summary", "tldr"], label: "Abstract", icon: "clipboard-list" },
	{ type: "info", aliases: [], label: "Info", icon: "info" },
	{ type: "todo", aliases: [], label: "Todo", icon: "circle-check" },
	{ type: "tip", aliases: ["hint", "important"], label: "Tip", icon: "flame" },
	{ type: "success", aliases: ["check", "done"], label: "Success", icon: "check" },
	{ type: "question", aliases: ["help", "faq"], label: "Question", icon: "circle-help" },
	{ type: "warning", aliases: ["caution", "attention"], label: "Warning", icon: "triangle-alert" },
	{ type: "failure", aliases: ["fail", "missing"], label: "Failure", icon: "x" },
	{ type: "danger", aliases: ["error"], label: "Danger", icon: "zap" },
	{ type: "bug", aliases: [], label: "Bug", icon: "bug" },
	{ type: "example", aliases: [], label: "Example", icon: "list" },
	{ type: "quote", aliases: ["cite"], label: "Quote", icon: "quote" },
]

export function resolveCalloutType(type: string): CalloutTypeDefinition {
	const name = normalizeCalloutName(type)
	const definition = calloutTypes.find(
		(candidate) => candidate.type === name || candidate.aliases.includes(name),
	)
	if (definition) return definition
	const note = calloutTypes[0]
	return name ? { ...note, label: formatCalloutLabel(name) } : note
}
