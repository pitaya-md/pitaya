import type { Element, HTMLElement } from "../dom/element"
import { createHtml } from "../dom/extensions"
import type { DocumentFragment } from "../dom/parent"
import { reportMissing } from "../missing"
import type { App } from "./app"
import {
	type BaseComponent,
	ButtonComponent,
	ColorComponent,
	type Content,
	DisplayValueComponent,
	DropdownComponent,
	ExtraButtonComponent,
	MomentFormatComponent,
	ProgressBarComponent,
	SearchComponent,
	SliderComponent,
	setContent,
	TextAreaComponent,
	TextComponent,
	ToggleComponent,
} from "./controls"
import { setTooltip, type TooltipOptions } from "./icons"
import type { Plugin } from "./plugin"

export class Setting {
	settingEl: HTMLElement
	infoEl: HTMLElement
	nameEl: HTMLElement
	descEl: HTMLElement
	controlEl: HTMLElement
	components: BaseComponent[] = []
	errorEl: HTMLElement | null = null

	constructor(containerEl: Element) {
		this.settingEl = createHtml("div", "setting-item", undefined, containerEl) as HTMLElement
		this.infoEl = createHtml("div", "setting-item-info", undefined, this.settingEl) as HTMLElement
		this.nameEl = createHtml("div", "setting-item-name", undefined, this.infoEl) as HTMLElement
		this.descEl = createHtml(
			"div",
			"setting-item-description",
			undefined,
			this.infoEl,
		) as HTMLElement
		this.controlEl = createHtml(
			"div",
			"setting-item-control",
			undefined,
			this.settingEl,
		) as HTMLElement
	}

	setName(name: Content): this {
		setContent(this.nameEl, name)
		return this
	}

	setDesc(description: Content): this {
		setContent(this.descEl, description)
		return this
	}

	setClass(name: string): this {
		this.settingEl.classList.add(...name.split(/\s+/).filter(Boolean))
		return this
	}

	setTooltip(tooltip: string, options?: TooltipOptions): this {
		setTooltip(this.nameEl, tooltip, options)
		return this
	}

	setHeading(): this {
		this.settingEl.classList.add("setting-item-heading")
		return this
	}

	setDisabled(disabled: boolean): this {
		this.settingEl.classList.toggle("is-disabled", disabled)
		for (const component of this.components) component.setDisabled(disabled)
		return this
	}

	setErrorMessage(message: string | null): this {
		this.errorEl?.remove()
		this.errorEl = null
		if (message) {
			this.errorEl = createHtml(
				"div",
				{ cls: "setting-item-error", text: message },
				undefined,
				this.infoEl,
			) as HTMLElement
		}
		return this
	}

	addButton(callback: (component: ButtonComponent) => unknown): this {
		return this.$add(new ButtonComponent(this.controlEl), callback)
	}

	addExtraButton(callback: (component: ExtraButtonComponent) => unknown): this {
		return this.$add(new ExtraButtonComponent(this.controlEl), callback)
	}

	addToggle(callback: (component: ToggleComponent) => unknown): this {
		this.settingEl.classList.add("mod-toggle")
		return this.$add(new ToggleComponent(this.controlEl), callback)
	}

	addText(callback: (component: TextComponent) => unknown): this {
		return this.$add(new TextComponent(this.controlEl), callback)
	}

	addSearch(callback: (component: SearchComponent) => unknown): this {
		return this.$add(new SearchComponent(this.controlEl), callback)
	}

	addTextArea(callback: (component: TextAreaComponent) => unknown): this {
		return this.$add(new TextAreaComponent(this.controlEl), callback)
	}

	addMomentFormat(callback: (component: MomentFormatComponent) => unknown): this {
		return this.$add(new MomentFormatComponent(this.controlEl), callback)
	}

	addDropdown(callback: (component: DropdownComponent) => unknown): this {
		return this.$add(new DropdownComponent(this.controlEl), callback)
	}

	addColorPicker(callback: (component: ColorComponent) => unknown): this {
		return this.$add(new ColorComponent(this.controlEl), callback)
	}

	addProgressBar(callback: (component: ProgressBarComponent) => unknown): this {
		return this.$add(new ProgressBarComponent(this.controlEl), callback)
	}

	addSlider(callback: (component: SliderComponent) => unknown): this {
		return this.$add(new SliderComponent(this.controlEl), callback)
	}

	addDisplayValue(callback: (component: DisplayValueComponent) => unknown): this {
		callback(new DisplayValueComponent(this.controlEl))
		return this
	}

	addComponent<Added extends BaseComponent>(create: (element: HTMLElement) => Added): this {
		this.components.push(create(this.controlEl))
		return this
	}

	// biome-ignore lint/suspicious/noThenProperty: Obsidian's API names this method `then`
	then(callback: (setting: this) => unknown): this {
		callback(this)
		return this
	}

	clear(): this {
		this.controlEl.replaceChildren()
		this.components = []
		return this
	}

	$add<Added extends BaseComponent>(component: Added, callback: (added: Added) => unknown): this {
		this.components.push(component)
		callback(component)
		return this
	}
}

export class SettingGroup {
	listEl: HTMLElement
	$groupEl: HTMLElement
	$heading: Setting | null = null

	constructor(containerEl: Element) {
		this.$groupEl = createHtml("div", "setting-group", undefined, containerEl) as HTMLElement
		this.listEl = createHtml("div", "setting-items", undefined, this.$groupEl) as HTMLElement
	}

	setHeading(text: Content): this {
		this.$header().setName(text)
		return this
	}

	addClass(...classes: string[]): this {
		this.$groupEl.classList.add(...classes)
		return this
	}

	addSetting(callback: (setting: Setting) => void): this {
		callback(new Setting(this.listEl))
		return this
	}

	addSearch(callback: (component: SearchComponent) => unknown): this {
		this.$header().addSearch(callback)
		return this
	}

	addExtraButton(callback: (component: ExtraButtonComponent) => unknown): this {
		this.$header().addExtraButton(callback)
		return this
	}

	/** Undocumented. The heading's buttons go here. */
	get controlEl(): HTMLElement {
		return this.$header().controlEl
	}

	$header(): Setting {
		if (!this.$heading) {
			this.$heading = new Setting(this.$groupEl).setHeading()
			this.$groupEl.insertBefore(this.$heading.settingEl, this.listEl)
		}
		return this.$heading
	}
}

type Dynamic<Value> = Value | (() => Value)

interface SettingControl {
	type: string
	key: string
	defaultValue?: unknown
	validate?: (value: unknown) => string | undefined | Promise<string | undefined>
	disabled?: Dynamic<boolean>
	placeholder?: string
	options?: Record<string, string>
	min?: number
	max?: number
	step?: number | "any"
	rows?: number
	displayFormat?: (value: number) => string
}

interface SettingDefinitionItem {
	type?: "group" | "list" | "page"
	name?: string
	desc?: string | DocumentFragment
	heading?: string
	cls?: string
	visible?: Dynamic<boolean>
	disabled?: Dynamic<boolean>
	control?: SettingControl
	render?: (setting: Setting, group: SettingGroup) => unknown
	action?: (element: HTMLElement, index: number) => void
	items?: SettingDefinitionItem[]
	page?: () => SettingPage
	displayValue?: Dynamic<string>
	status?: Dynamic<"warning" | null>
	extraButtons?: ((component: ExtraButtonComponent) => unknown)[]
	emptyState?: Content
	onDelete?: (index: number) => void
	addItem?: { name: string; action: (element: HTMLElement) => void }
	onReorder?: unknown
	search?: unknown
}

function resolve<Value>(value: Dynamic<Value> | undefined, fallback: Value): Value {
	return (typeof value === "function" ? (value as () => Value)() : value) ?? fallback
}

export abstract class SettingPage {
	rootEl = createHtml("div", "setting-page") as HTMLElement
	titlebarEl = createHtml("div", "setting-page-titlebar", undefined, this.rootEl) as HTMLElement
	containerEl = createHtml("div", "setting-page-content", undefined, this.rootEl) as HTMLElement
	title = ""

	abstract display(): void

	hide(): void {}
}

interface DomState {
	definition: SettingDefinitionItem
	setting: Setting
}

export abstract class SettingTab {
	icon = "settings"
	id = ""
	name = ""
	app: App
	containerEl = createHtml("div", "vertical-tab-content") as HTMLElement
	settingItems: SettingDefinitionItem[] = []
	$states: DomState[] = []
	$cleanups: (() => void)[] = []

	constructor(app: App) {
		this.app = app
	}

	getSettingDefinitions(): SettingDefinitionItem[] {
		return []
	}

	update(): void {
		this.settingItems = this.getSettingDefinitions() ?? []
		if (this.containerEl.isConnected) this.$render()
	}

	getControlValue(key: string): unknown {
		return this.app.vault.getConfig(key)
	}

	setControlValue(key: string, value: unknown): void | Promise<void> {
		this.app.vault.setConfig(key, value)
	}

	refreshDomState(): void {
		for (const { definition, setting } of this.$states) {
			setting.settingEl.style.setProperty(
				"display",
				resolve(definition.visible, true) ? null : "none",
			)
			const disabled = resolve(definition.control?.disabled ?? definition.disabled, false)
			if (disabled !== setting.settingEl.classList.contains("is-disabled")) {
				setting.setDisabled(disabled)
			}
		}
	}

	display(): void | Promise<void> {}

	hide(): void {}

	/**
	 * Definitions take the place of `display()` when a tab provides any. Nobody waits for an async
	 * `display()`, because a tab may wait for a click inside itself.
	 */
	$show(): void {
		this.settingItems = this.getSettingDefinitions() ?? []
		if (this.settingItems.length > 0) this.$render()
		else this.app.$watch(this.display())
	}

	$close(): void {
		this.$clear()
		this.hide()
	}

	$clear(): void {
		for (const cleanup of this.$cleanups.splice(0)) cleanup()
		this.$states = []
	}

	$render(): void {
		this.$clear()
		this.containerEl.replaceChildren()
		this.$renderItems(this.settingItems, this.containerEl)
	}

	$renderItems(items: SettingDefinitionItem[], container: HTMLElement): void {
		let loose: SettingGroup | null = null
		items.forEach((item, index) => {
			if (item.type === "group" || item.type === "list") {
				loose = null
				if (resolve(item.visible, true)) this.$renderGroup(item, container)
				return
			}
			loose ??= new SettingGroup(container)
			this.$renderItem(item, loose, index)
		})
	}

	$renderGroup(definition: SettingDefinitionItem, container: HTMLElement): void {
		const group = new SettingGroup(container)
		if (definition.heading) group.setHeading(definition.heading)
		if (definition.cls) group.addClass(...definition.cls.split(/\s+/).filter(Boolean))
		for (const button of definition.extraButtons ?? []) group.addExtraButton(button)
		if (definition.search) reportMissing("SettingDefinitionGroup.search")
		if (definition.onReorder) reportMissing("SettingDefinitionList.onReorder")
		const items = definition.items ?? []
		if (items.length === 0 && definition.emptyState) {
			group.addSetting((setting) => setting.setDesc(definition.emptyState as Content))
		}
		items.forEach((item, index) => {
			const setting = this.$renderItem(item, group, index)
			if (definition.onDelete) {
				setting.addExtraButton((button) =>
					button.setIcon("trash-2").onClick(() => definition.onDelete?.(index)),
				)
			}
		})
		const { addItem } = definition
		if (addItem) {
			group.addSetting((setting) =>
				setting.addButton((button) =>
					button.setButtonText(addItem.name).onClick(() => addItem.action(setting.settingEl)),
				),
			)
		}
	}

	$renderItem(definition: SettingDefinitionItem, group: SettingGroup, index: number): Setting {
		const setting = new Setting(group.listEl)
		if (definition.name) setting.setName(definition.name)
		if (definition.desc) {
			setting.setDesc(
				typeof definition.desc === "string"
					? definition.desc
					: (definition.desc.cloneNode(true) as DocumentFragment),
			)
		}
		if (definition.control) this.$renderControl(definition.control, setting)
		else if (definition.render) {
			const cleanup = definition.render(setting, group)
			if (typeof cleanup === "function") this.$cleanups.push(cleanup as () => void)
		} else if (definition.type === "page") this.$renderPageLink(definition, setting)
		else if (definition.action) {
			setting.settingEl.addEventListener("click", () => {
				if (!resolve(definition.disabled, false)) definition.action?.(setting.settingEl, index)
			})
		}
		this.$states.push({ definition, setting })
		if (!resolve(definition.visible, true)) setting.settingEl.style.setProperty("display", "none")
		if (resolve(definition.control?.disabled ?? definition.disabled, false)) {
			setting.setDisabled(true)
		}
		return setting
	}

	$renderPageLink(definition: SettingDefinitionItem, setting: Setting): void {
		setting.addDisplayValue((display) =>
			display
				.setValue(resolve(definition.displayValue, ""))
				.setStatus(resolve(definition.status, null)),
		)
		setting.settingEl.addEventListener("click", () => {
			this.$clear()
			if (definition.page) {
				const page = definition.page()
				this.containerEl.replaceChildren(page.rootEl)
				page.display()
				this.$cleanups.push(() => page.hide())
			} else {
				this.containerEl.replaceChildren()
				this.$renderItems(definition.items ?? [], this.containerEl)
			}
		})
	}

	$renderControl(control: SettingControl, setting: Setting): void {
		const current = this.getControlValue(control.key) ?? control.defaultValue
		const save = async (value: unknown) => {
			const problem = await control.validate?.(value)
			setting.setErrorMessage(problem || null)
			if (problem) return
			await this.setControlValue(control.key, value)
			this.refreshDomState()
		}
		const text = (component: TextComponent | TextAreaComponent | SearchComponent) => {
			if (control.placeholder) component.setPlaceholder(control.placeholder)
			component.setValue(`${current ?? ""}`).onChange(save)
		}
		switch (control.type) {
			case "toggle":
				setting.addToggle((toggle) => toggle.setValue(Boolean(current)).onChange(save))
				return
			case "dropdown":
				setting.addDropdown((dropdown) =>
					dropdown
						.addOptions(control.options ?? {})
						.setValue(`${current ?? ""}`)
						.onChange(save),
				)
				return
			case "textarea":
				setting.addTextArea((area) => {
					if (control.rows) area.inputEl.setAttribute("rows", control.rows)
					text(area)
				})
				return
			case "number":
				setting.addText((input) => {
					input.inputEl.type = "number"
					for (const name of ["min", "max", "step"] as const) {
						if (control[name] !== undefined) input.inputEl.setAttribute(name, control[name])
					}
					input.setValue(`${current ?? ""}`).onChange((value) => save(Number(value)))
				})
				return
			case "slider":
				setting.addSlider((slider) => {
					if (control.displayFormat) slider.setDisplayFormat(control.displayFormat)
					slider
						.setLimits(control.min ?? 0, control.max ?? 100, control.step ?? 1)
						.setValue(Number(current ?? control.min ?? 0))
						.onChange(save)
				})
				return
			case "color":
				setting.addColorPicker((color) => color.setValue(`${current ?? "#000000"}`).onChange(save))
				return
			case "file":
			case "folder":
				reportMissing(`setting control "${control.type}" suggestions`)
				setting.addSearch(text)
				return
			case "text":
				setting.addText(text)
				return
			default:
				reportMissing(`setting control "${control.type}"`)
		}
	}
}

export abstract class PluginSettingTab extends SettingTab {
	plugin: Plugin

	constructor(app: App, plugin: Plugin) {
		super(app)
		this.plugin = plugin
		this.id = plugin.manifest.id
		this.name = plugin.manifest.name
	}

	override getControlValue(key: string): unknown {
		return (this.plugin.settings as Record<string, unknown> | undefined)?.[key]
	}

	override async setControlValue(key: string, value: unknown): Promise<void> {
		const settings = (this.plugin.settings ?? {}) as Record<string, unknown>
		settings[key] = value
		this.plugin.settings = settings
		await this.plugin.saveData(settings)
	}
}
