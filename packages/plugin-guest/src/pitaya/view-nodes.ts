import type {
	ViewDescriptor,
	ViewInputNode,
	ViewNode,
	ViewTableCellValue,
	ViewTableNode,
	ViewTabsNode,
} from "@pitaya.md/api"
import type { Element, HTMLInputElement } from "../dom/element"
import { getIcon } from "../obsidian/icons"
import type { ViewElement } from "./view-elements"

export type Dispatch = (action: string, payload?: unknown) => void

type Classes = Record<string, unknown>

const buttonClasses = {
	primary: "mod-cta",
	secondary: "",
	outline: "mod-outline",
	ghost: "mod-ghost",
	danger: "mod-warning",
} as const

function classes(base: string, modifiers: Classes = {}): string {
	const names = Object.entries(modifiers).flatMap(([name, value]) =>
		value ? [value === true ? `is-${name}` : `${name}-${value}`] : [],
	)
	return [`view-${base}`, ...names].join(" ")
}

const inputValue = (element: Element) => (element as HTMLInputElement).value

function span(cls: string, text: string): ViewElement {
	return { tag: "span", key: cls, classes: `view-${cls}`, text }
}

function optional(cls: string, text: string | undefined): ViewElement[] {
	return text ? [span(cls, text)] : []
}

/** The app has some of the icons of Lucide. Another one leaves no hole beside a text. */
function icon(name: string | undefined): ViewElement[] {
	return name && getIcon(name)
		? [{ tag: "span", key: "icon", classes: "view-icon", icon: name }]
		: []
}

/** An icon that has no text beside it always shows something. */
export const loneIcon = (name: string) => (getIcon(name) ? name : "puzzle")

function group(cls: string, children: ViewElement[]): ViewElement {
	return { tag: "div", key: cls, classes: `view-${cls}`, children }
}

function field(label: string | undefined, control: ViewElement): ViewElement {
	return label ? group("field", [span("label", label), control]) : control
}

function cellText(value: ViewTableCellValue | undefined): string {
	if (value === null || value === undefined) return ""
	if (typeof value === "boolean") return value ? "Yes" : "No"
	return `${value}`
}

/** Turns the nodes that a view returns into elements. What the user does goes to `dispatch`. */
export function toElements(descriptor: ViewDescriptor, dispatch: Dispatch): ViewElement[] {
	const press = (action: string | undefined, payload?: unknown) =>
		action ? { click: () => dispatch(action, payload) } : undefined
	const change = (type: string, action: string | undefined, read: (element: Element) => unknown) =>
		action ? { [type]: (element: Element) => dispatch(action, read(element)) } : undefined
	const children = (node: { children?: ViewDescriptor }) =>
		node.children ? toElements(node.children, dispatch) : []

	function input(node: ViewInputNode): ViewElement {
		const { inputType = "text", value, min, max, step } = node
		const read = (element: Element) => {
			const entered = inputValue(element)
			return inputType === "number" && entered !== "" ? Number(entered) : entered
		}
		return field(node.label, {
			tag: "input",
			key: "input",
			attributes: {
				// The app has no picker of colors for plugins, and the text of one can be written.
				type: inputType === "color" ? "text" : inputType,
				placeholder: node.placeholder,
				"aria-label": node.label ?? node.placeholder,
				min,
				max,
				step,
			},
			value: value === undefined ? undefined : `${value}`,
			disabled: node.disabled ?? false,
			on: change("input", node.action, read),
		})
	}

	function tabs({ tabs, value, action }: ViewTabsNode): ViewElement {
		const active = tabs.find((tab) => tab.value === value)
		return group("tabs", [
			{
				tag: "div",
				key: "list",
				classes: "view-tab-list",
				attributes: { role: "tablist" },
				children: tabs.map((tab) => ({
					tag: "button",
					key: tab.value,
					classes: classes("tab", { active: tab === active }),
					attributes: { role: "tab", "aria-selected": `${tab === active}` },
					disabled: tab.disabled ?? false,
					on: press(action, tab.value),
					children: [...icon(tab.icon), span("tab-label", tab.label)],
				})),
			},
			...(active
				? [
						{
							tag: "div",
							key: `panel:${active.value}`,
							classes: "view-tab-panel",
							children: toElements(active.children, dispatch),
						},
					]
				: []),
		])
	}

	function table({ columns, rows, emptyMessage }: ViewTableNode): ViewElement {
		if (rows.length === 0) return span("table-empty", emptyMessage ?? "No rows")
		const row = (key: string, cells: ViewElement[], extra: Partial<ViewElement> = {}) => ({
			tag: "tr",
			key,
			children: cells,
			...extra,
		})
		const heads = columns.map(({ key, label, align = "start" }) => ({
			tag: "th",
			key,
			classes: `align-${align}`,
			text: label,
		}))
		return {
			tag: "table",
			classes: "view-table",
			children: [
				{ tag: "thead", children: [row("head", heads)] },
				{
					tag: "tbody",
					children: rows.map(({ key, cells, action, payload, disabled }, position) =>
						row(
							`${key ?? position}`,
							columns.map((column) => ({
								tag: "td",
								key: column.key,
								classes: `align-${column.align ?? "start"}`,
								text: cellText(cells[column.key]),
							})),
							{
								classes: classes("table-row", { pressable: action && !disabled, disabled }),
								on: disabled ? undefined : press(action, payload),
							},
						),
					),
				},
			],
		}
	}

	function element(node: ViewNode): ViewElement {
		switch (node.type) {
			case "stack": {
				const { gap = "sm", align } = node
				return { tag: "div", classes: classes("stack", { gap, align }), children: children(node) }
			}
			case "row": {
				const { gap = "sm", align = "center", justify, wrap } = node
				return {
					tag: "div",
					classes: classes("row", { gap, align, justify, wrapping: wrap }),
					children: children(node),
				}
			}
			case "text": {
				const { tone, size, weight, value } = node
				return { tag: "div", classes: classes("text", { tone, size, weight }), text: value }
			}
			case "heading":
				return { tag: `h${node.level ?? 3}`, classes: "view-heading", text: node.value }
			case "button":
			case "icon-button": {
				const { type, label, variant = type === "button" ? "secondary" : "ghost", size } = node
				const isIcon = type === "icon-button"
				return {
					tag: "button",
					classes: `${classes(type, { size })} ${buttonClasses[variant]}`.trim(),
					attributes: isIcon ? { "aria-label": label } : {},
					disabled: node.disabled ?? false,
					on: press(node.action, node.payload),
					children: isIcon
						? icon(loneIcon(node.icon))
						: [...icon(node.icon), span("button-label", label), ...children(node)],
				}
			}
			case "input":
				return input(node)
			case "textarea":
				return field(node.label, {
					tag: "textarea",
					key: "input",
					attributes: {
						placeholder: node.placeholder,
						"aria-label": node.label ?? node.placeholder,
						rows: 4,
					},
					value: node.value,
					disabled: node.disabled ?? false,
					on: change("input", node.action, inputValue),
				})
			case "toggle": {
				const { label, checked, disabled = false, action } = node
				return group("control-row", [
					span("control-label", label),
					{
						tag: "div",
						key: "switch",
						classes: `checkbox-container${checked ? " is-enabled" : ""}${disabled ? " is-disabled" : ""}`,
						attributes: { "aria-label": label },
						on: disabled ? undefined : press(action, !checked),
					},
				])
			}
			case "checkbox":
				return {
					tag: "label",
					classes: "view-checkbox",
					children: [
						{
							tag: "input",
							key: "input",
							attributes: { type: "checkbox", "aria-label": node.label },
							checked: node.checked,
							disabled: node.disabled ?? false,
							on: change("change", node.action, (box) => (box as HTMLInputElement).checked),
						},
						span("control-label", node.label),
					],
				}
			case "select":
				return field(node.label, {
					tag: "select",
					key: "input",
					classes: "dropdown",
					attributes: { "aria-label": node.label },
					value: node.value ?? node.options[0]?.value ?? "",
					disabled: node.disabled ?? false,
					on: change("change", node.action, inputValue),
					children: node.options.map(({ value, label }) => ({
						tag: "option",
						key: value,
						attributes: { value },
						text: label,
					})),
				})
			case "slider":
				return field(node.label, {
					tag: "input",
					key: "input",
					attributes: {
						type: "range",
						min: node.min ?? 0,
						max: node.max ?? 100,
						step: node.step ?? 1,
						"aria-label": node.label,
					},
					value: `${node.value}`,
					disabled: node.disabled ?? false,
					on: change("change", node.action, (range) => Number(inputValue(range))),
				})
			case "icon": {
				const { name, label, tone, size } = node
				return {
					tag: "span",
					classes: classes("icon", { tone, size }),
					attributes: { "aria-label": label },
					icon: loneIcon(name),
				}
			}
			case "separator":
				return { tag: "hr", classes: "view-separator" }
			case "list":
				return {
					tag: "div",
					classes: "view-list",
					attributes: { role: "list" },
					children: children(node),
				}
			case "list-item":
				return {
					tag: node.action ? "button" : "div",
					classes: classes("list-item", { pressable: node.action, disabled: node.disabled }),
					disabled: node.action ? (node.disabled ?? false) : undefined,
					on: press(node.action, node.payload),
					children: children(node),
				}
			case "scroll-area":
				return {
					tag: "div",
					classes: classes("scroll-area", { size: node.size ?? "md" }),
					children: children(node),
				}
			case "badge":
				return {
					tag: "span",
					classes: classes("badge", { tone: node.tone }),
					text: node.value,
				}
			case "progress": {
				const { value, label } = node
				if (value === undefined) return span("progress-label", label ?? "Working…")
				return group("field", [
					...optional("label", label),
					{
						tag: "progress",
						key: "progress",
						attributes: { max: 100, value: Math.min(100, Math.max(0, value)), "aria-label": label },
					},
				])
			}
			case "empty":
				return group("empty", [...icon(node.icon), span("empty-message", node.message)])
			case "markdown":
				return { tag: "div", classes: "markdown-rendered", markdown: node.content }
			case "setting-row":
				return {
					tag: "div",
					classes: `setting-item${node.disabled ? " is-disabled" : ""}`,
					children: [
						{
							tag: "div",
							key: "info",
							classes: "setting-item-info",
							children: [
								{ tag: "div", key: "name", classes: "setting-item-name", text: node.label },
								...(node.description
									? [
											{
												tag: "div",
												key: "description",
												classes: "setting-item-description",
												text: node.description,
											},
										]
									: []),
							],
						},
						{
							tag: "div",
							key: "control",
							classes: "setting-item-control",
							children: children(node),
						},
					],
				}
			case "item":
				return {
					tag: node.action ? "button" : "div",
					classes: classes("item", { pressable: node.action, disabled: node.disabled }),
					disabled: node.action ? (node.disabled ?? false) : undefined,
					on: press(node.action, node.payload),
					children: [
						...icon(node.icon),
						group("item-content", [
							span("item-title", node.title),
							...optional("item-description", node.description),
							...children(node),
						]),
						...optional("badge", node.badge),
					],
				}
			case "alert":
				return {
					tag: "div",
					classes: classes("alert", { tone: node.tone }),
					attributes: { role: "alert" },
					children: [
						...icon(node.icon),
						group("item-content", [
							...optional("alert-title", node.title),
							...optional("alert-message", node.message),
							...children(node),
						]),
					],
				}
			case "tabs":
				return tabs(node)
			case "table":
				return table(node)
			default:
				throw new Error(`Unknown view node "${(node as { type: unknown }).type}"`)
		}
	}

	const nodes = Array.isArray(descriptor) ? descriptor : [descriptor]
	return nodes.map((node, position) => ({
		...element(node),
		key: `${node.type}:${node.key ?? position}`,
	}))
}
