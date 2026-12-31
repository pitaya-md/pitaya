import type { Element, HTMLElement } from "../dom/element"
import { type KeyboardEvent, MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import { getCurrentDocument, type Node } from "../dom/node"
import type { MenuInfo, ShownMenuEntry } from "../host"
import type { App } from "./app"
import { Component } from "./component"
import { ButtonComponent, type Content, setContent, ToggleComponent } from "./controls"
import { setIcon } from "./icons"
import { Scope } from "./keymap"
import { currentApp } from "./markdown"
import { placeBeside } from "./placement"

type Cancelable = MouseEvent | KeyboardEvent

function div(cls: string, parent: Node | null = null): HTMLElement {
	return createHtml("div", cls, undefined, parent) as HTMLElement
}

function body(): HTMLElement {
	return getCurrentDocument().body as HTMLElement
}

export class Modal {
	app: App
	scope: Scope
	containerEl = div("modal-container mod-dim")
	bgEl = div("modal-bg", this.containerEl)
	modalEl = div("modal", this.containerEl)
	closeButtonEl = div("modal-close-button mod-raised clickable-icon", this.modalEl)
	headerEl = div("modal-header", this.modalEl)
	titleEl = div("modal-title", this.headerEl)
	contentEl = div("modal-content", this.modalEl)
	shouldRestoreSelection = true
	$closed: (() => unknown) | null = null

	constructor(app: App) {
		this.app = app
		this.scope = new Scope(app.scope)
		this.scope.register([], "Escape", () => {
			this.close()
			return false
		})
		this.bgEl.addEventListener("click", () => this.close())
		this.closeButtonEl.addEventListener("click", () => this.close())
	}

	open(): void {
		if (this.containerEl.isConnected) return
		body().appendChild(this.containerEl)
		this.app.keymap.pushScope(this.scope)
		this.app.$watch(this.onOpen())
	}

	onHistoryBack(): void {
		this.close()
	}

	close(): void {
		if (!this.containerEl.isConnected) return
		this.app.keymap.popScope(this.scope)
		this.onClose()
		this.containerEl.remove()
		this.$closed?.()
	}

	onOpen(): void | Promise<void> {}

	onClose(): void {}

	setTitle(title: string): this {
		this.titleEl.textContent = title
		return this
	}

	setContent(content: Content): this {
		setContent(this.contentEl, content)
		return this
	}

	setCloseCallback(callback: () => unknown): this {
		this.$closed = callback
		return this
	}
}

class ConfirmationButton extends ButtonComponent {
	$modal: ConfirmationModal

	constructor(modal: ConfirmationModal) {
		super(modal.buttonContainerEl)
		this.$modal = modal
	}

	override onClick(handler: (event: MouseEvent) => unknown): this {
		this.buttonEl.addEventListener("click", async (event) => {
			await handler(event as MouseEvent)
			this.$modal.close()
		})
		return this
	}

	setInitialFocus(): this {
		queueMicrotask(() => this.buttonEl.focus())
		return this
	}

	setSecondary(): this {
		return this.setClass("mod-secondary")
	}

	setCancel(): this {
		return this.setClass("mod-cancel")
	}
}

export class ConfirmationModal extends Modal {
	buttonContainerEl = div("modal-button-container", this.modalEl)

	constructor(app: App) {
		super(app)
		this.modalEl.classList.add("mod-confirmation")
	}

	addClass(name: string): this {
		this.modalEl.classList.add(...name.split(/\s+/).filter(Boolean))
		return this
	}

	addCheckbox(label: string, callback: (value: boolean) => unknown): this {
		const row = createHtml("label", "mod-checkbox", undefined, this.buttonContainerEl)
		new ToggleComponent(row).onChange(callback)
		row.appendChild(getCurrentDocument().createTextNode(label))
		return this
	}

	addButton(callback: (button: ConfirmationButton) => unknown): this {
		callback(new ConfirmationButton(this))
		return this
	}

	addCancelButton(text = "Cancel"): this {
		return this.addButton((button) =>
			button
				.setButtonText(text)
				.setCancel()
				.onClick(() => {}),
		)
	}
}

export interface NoticeSink {
	shown(id: number, text: string, duration: number): void
	hidden(id: number): void
}

const DEFAULT_NOTICE_DURATION = 5_000

export class Notice {
	static $sink: NoticeSink
	static $nextId = 1

	containerEl = div("notice-container")
	noticeEl = div("notice", this.containerEl)
	messageEl = div("notice-message", this.noticeEl)
	readonly $id = Notice.$nextId++
	readonly $duration: number
	$timer: number | null = null

	constructor(message: Content, duration = DEFAULT_NOTICE_DURATION) {
		this.$duration = duration
		body().appendChild(this.containerEl)
		this.noticeEl.addEventListener("click", () => this.hide())
		this.setMessage(message)
		if (duration > 0) this.$timer = setTimeout(() => this.hide(), duration)
	}

	setMessage(message: Content): this {
		setContent(this.messageEl, message)
		Notice.$sink.shown(this.$id, this.messageEl.textContent ?? "", this.$duration)
		return this
	}

	hide(): void {
		if (!this.containerEl.isConnected) return
		clearTimeout(this.$timer)
		this.containerEl.remove()
		Notice.$sink.hidden(this.$id)
	}
}

export class MenuSeparator {
	dom = div("menu-separator")
	section = ""
}

export class MenuItem {
	dom = div("menu-item tappable")
	iconEl = div("menu-item-icon", this.dom)
	titleEl = div("menu-item-title", this.dom)
	checked: boolean | null = null
	disabled = false
	section = ""
	submenu: Menu | null = null
	readonly menu: Menu
	$clicked: ((event: Cancelable) => unknown) | null = null
	$icon: string | null = null

	constructor(menu: Menu) {
		this.menu = menu
		this.dom.addEventListener("click", (event) => this.handleEvent(event as MouseEvent))
	}

	setTitle(title: Content): this {
		setContent(this.titleEl, title)
		return this
	}

	setIcon(icon: string | null): this {
		this.$icon = icon
		setIcon(this.iconEl, icon ?? "")
		return this
	}

	setActive(active: boolean): this {
		return this.setChecked(active)
	}

	setChecked(checked: boolean | null): this {
		this.checked = checked
		this.dom.classList.toggle("mod-checked", checked === true)
		return this
	}

	setDisabled(disabled: boolean): this {
		this.disabled = disabled
		this.dom.classList.toggle("is-disabled", disabled)
		return this
	}

	setWarning(warning: boolean): this {
		this.dom.classList.toggle("is-warning", warning)
		return this
	}

	setIsLabel(label: boolean): this {
		this.dom.classList.toggle("is-label", label)
		return this
	}

	onClick(callback: (event: Cancelable) => unknown): this {
		this.$clicked = callback
		return this
	}

	setSection(section: string): this {
		this.section = section
		return this
	}

	setSubmenu(): Menu {
		this.submenu ??= new Menu()
		this.dom.classList.add("has-submenu")
		return this.submenu
	}

	handleEvent(event: Cancelable): void {
		if (this.disabled || this.dom.classList.contains("is-label")) return
		if (this.submenu) {
			this.submenu.$parent = this.menu
			this.submenu.$openAt(this.dom)
			return
		}
		this.menu.$root().hide()
		const { $clicked } = this
		if ($clicked) currentApp().$answer(this.titleEl.textContent ?? "", () => $clicked(event))
	}
}

interface MenuPosition {
	x: number
	y: number
	width?: number
	left?: boolean
}

export class Menu extends Component {
	dom = div("menu")
	items: (MenuItem | MenuSeparator)[] = []
	sections: string[] = []
	$parent: Menu | null = null
	readonly $hidden: (() => unknown)[] = []
	static $active: { event: object; menu: Menu } | null = null
	static $sink: (menu: MenuInfo) => void
	static $nextId = 1
	/** The menu that the host shows, or showed last. A choice can come after the menu is gone. */
	static $shown: { id: number; menu: Menu; items: MenuItem[] } | null = null

	setNoIcon(): this {
		this.dom.classList.add("mod-no-icon")
		return this
	}

	setUseNativeMenu(_useNativeMenu: boolean): this {
		return this
	}

	addItem(callback: (item: MenuItem) => unknown): this {
		const item = new MenuItem(this)
		this.items.push(item)
		callback(item)
		return this
	}

	addSeparator(): this {
		this.items.push(new MenuSeparator())
		return this
	}

	addSections(sections: string[]): this {
		this.sections.push(...sections)
		return this
	}

	setParentElement(element: Element): this {
		this.dom.setAttribute("data-parent-node", element.$id)
		return this
	}

	showAtMouseEvent(event: MouseEvent): this {
		return this.showAtPosition({ x: event.clientX, y: event.clientY })
	}

	showAtPosition({ x, y, width, left }: MenuPosition): this {
		this.dom.style.setProperty("left", `${x}px`)
		this.dom.style.setProperty("top", `${y}px`)
		if (width !== undefined) this.dom.style.setProperty("min-width", `${width}px`)
		this.dom.classList.toggle("mod-left", left === true)
		const shown = { id: Menu.$nextId++, menu: this, items: [] as MenuItem[] }
		const entries = this.$entries(shown.items)
		if (entries.length === 0) return this
		this.$show()
		Menu.$shown = shown
		Menu.$sink({ id: shown.id, x, y, entries })
		return this
	}

	/** Answers with the items instead of a menu of its own, for the host to put into its menu. */
	$offer(): MenuInfo | null {
		const shown = { id: Menu.$nextId++, menu: this, items: [] as MenuItem[] }
		const entries = this.$entries(shown.items)
		if (entries.length === 0) return null
		Menu.$shown = shown
		return { id: shown.id, x: 0, y: 0, entries }
	}

	onHistoryBack(): void {
		this.hide()
	}

	hide(): this {
		if (!this.dom.isConnected) return this
		for (const item of this.items) if (item instanceof MenuItem) item.submenu?.hide()
		this.dom.remove()
		this.unload()
		for (const callback of this.$hidden) callback()
		return this
	}

	close(): void {
		this.hide()
	}

	onHide(callback: () => unknown): void {
		this.$hidden.push(callback)
	}

	static forEvent(event: object): Menu {
		if (Menu.$active?.event === event) return Menu.$active.menu
		const menu = new Menu()
		Menu.$active = { event, menu }
		queueMicrotask(() => {
			Menu.$active = null
			if (menu.items.length > 0) menu.showAtMouseEvent(event as MouseEvent)
		})
		return menu
	}

	$root(): Menu {
		return this.$parent?.$root() ?? this
	}

	$openAt(element: Element): void {
		this.dom.setAttribute("data-anchor-node", element.$id)
		this.$show()
	}

	/** The items of each section, in the order in which they show. */
	$groups(): (MenuItem | MenuSeparator)[][] {
		const order = [...this.sections]
		for (const { section } of this.items) if (!order.includes(section)) order.push(section)
		const groups = order.map((section) => this.items.filter((item) => item.section === section))
		return groups.filter((group) => group.length > 0)
	}

	$show(): void {
		const children: Node[] = []
		for (const group of this.$groups()) {
			if (children.length > 0) children.push(new MenuSeparator().dom)
			children.push(...group.map((item) => item.dom))
		}
		this.dom.replaceChildren(...children)
		if (!this.dom.isConnected) body().appendChild(this.dom)
		this.load()
	}

	/** What the host draws. `items` gets the items that it can choose, by their index. */
	$entries(items: MenuItem[]): ShownMenuEntry[] {
		const entries: ShownMenuEntry[] = []
		for (const group of this.$groups()) {
			if (entries.length > 0) entries.push({ type: "separator" })
			for (const item of group) {
				if (item instanceof MenuSeparator) {
					entries.push({ type: "separator" })
					continue
				}
				const title = item.titleEl.textContent ?? ""
				if (item.submenu) {
					item.submenu.$parent = this
					entries.push({ type: "heading", title }, ...item.submenu.$entries(items))
				} else if (item.dom.classList.contains("is-label")) {
					entries.push({ type: "heading", title })
				} else {
					entries.push({
						type: "item",
						index: items.push(item) - 1,
						title,
						icon: item.$icon,
						checked: item.checked === true,
						disabled: item.disabled,
						warning: item.dom.classList.contains("is-warning"),
					})
				}
			}
		}
		return entries
	}
}

/** The host's menu is gone. `chosen` is an index of `Menu.$entries`. */
export function closeMenu(id: number, chosen: number | null): void {
	const shown = Menu.$shown
	if (shown?.id !== id) return
	shown.menu.hide()
	if (chosen !== null) {
		shown.items[chosen]?.handleEvent(new MouseEvent("click", { bubbles: true, cancelable: true }))
	}
}

export const PopoverState = { Showing: 0, Shown: 1, Hiding: 2, Hidden: 3 }

interface HoverParent {
	hoverPopover: HoverPopover | null
}

export class HoverPopover extends Component {
	hoverEl = div("popover hover-popover")
	state = PopoverState.Hidden
	readonly parent: HoverParent
	readonly targetEl: Element | null

	constructor(parent: HoverParent, targetEl: Element | null, waitTime = 300) {
		super()
		this.parent = parent
		this.targetEl = targetEl
		parent.hoverPopover?.hide()
		parent.hoverPopover = this
		this.state = PopoverState.Showing
		const timer = setTimeout(() => this.show(), waitTime)
		this.register(() => clearTimeout(timer))
		targetEl?.addEventListener("mouseleave", () => this.hide())
	}

	show(): void {
		if (this.state !== PopoverState.Showing) return
		this.state = PopoverState.Shown
		if (this.targetEl) placeBeside(this.hoverEl, this.targetEl)
		body().appendChild(this.hoverEl)
		this.load()
	}

	hide(): void {
		if (this.state === PopoverState.Hidden) return
		this.state = PopoverState.Hidden
		this.hoverEl.remove()
		if (this.parent.hoverPopover === this) this.parent.hoverPopover = null
		this.unload()
	}
}
