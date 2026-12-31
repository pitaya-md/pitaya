import moment from "moment"
import type {
	Element,
	HTMLButtonElement,
	HTMLElement,
	HTMLInputElement,
	HTMLSelectElement,
	HTMLTextAreaElement,
} from "../dom/element"
import type { MouseEvent } from "../dom/events"
import { createHtml } from "../dom/extensions"
import { DocumentFragment } from "../dom/parent"
import { reportMissing } from "../missing"
import { setIcon, setTooltip, type TooltipOptions } from "./icons"

export type Content = string | DocumentFragment

export function setContent(element: Element, content: Content): void {
	if (content instanceof DocumentFragment) element.replaceChildren(content)
	else element.textContent = content ?? ""
}

export abstract class BaseComponent {
	disabled = false

	// biome-ignore lint/suspicious/noThenProperty: Obsidian's API names this method `then`
	then(callback: (component: this) => unknown): this {
		callback(this)
		return this
	}

	setDisabled(disabled: boolean): this {
		this.disabled = disabled
		return this
	}
}

export abstract class ValueComponent<Value> extends BaseComponent {
	registerOptionListener(listeners: Record<string, (value?: Value) => Value>, key: string): this {
		listeners[key] = (value) => {
			if (value !== undefined) this.setValue(value)
			return this.getValue()
		}
		return this
	}

	abstract getValue(): Value
	abstract setValue(value: Value): this
}

type FormElement = Element & { disabled: boolean }

abstract class ElementComponent<Value> extends ValueComponent<Value> {
	$changed: ((value: Value) => unknown) | null = null

	abstract get $element(): FormElement

	onChange(callback: (value: Value) => unknown): this {
		this.$changed = callback
		return this
	}

	override setDisabled(disabled: boolean): this {
		this.$element.disabled = disabled
		return super.setDisabled(disabled)
	}
}

export abstract class AbstractTextComponent<
	Input extends HTMLInputElement | HTMLTextAreaElement,
> extends ElementComponent<string> {
	inputEl: Input

	constructor(inputEl: Input) {
		super()
		this.inputEl = inputEl
		inputEl.addEventListener("input", () => this.onChanged())
	}

	get $element(): FormElement {
		return this.inputEl
	}

	getValue(): string {
		return this.inputEl.value
	}

	setValue(value: string): this {
		this.inputEl.value = value
		return this
	}

	setPlaceholder(placeholder: string): this {
		this.inputEl.setAttribute("placeholder", placeholder)
		return this
	}

	onChanged(): void {
		this.$changed?.(this.getValue())
	}
}

function input(container: Element, type: string): HTMLInputElement {
	return createHtml(
		"input",
		{ type, attr: { spellcheck: "false" } },
		undefined,
		container,
	) as HTMLInputElement
}

export class TextComponent extends AbstractTextComponent<HTMLInputElement> {
	constructor(containerEl: Element) {
		super(input(containerEl, "text"))
	}
}

export class TextAreaComponent extends AbstractTextComponent<HTMLTextAreaElement> {
	constructor(containerEl: Element) {
		super(
			createHtml(
				"textarea",
				{ attr: { spellcheck: "false" } },
				undefined,
				containerEl,
			) as HTMLTextAreaElement,
		)
	}
}

export class SearchComponent extends AbstractTextComponent<HTMLInputElement> {
	containerEl: Element
	clearButtonEl: Element

	constructor(containerEl: Element) {
		const wrapper = createHtml("div", "search-input-container", undefined, containerEl)
		const inputEl = input(wrapper, "search")
		super(inputEl)
		this.containerEl = wrapper
		this.clearButtonEl = createHtml("div", "search-input-clear-button", undefined, wrapper)
		this.clearButtonEl.addEventListener("click", () => {
			this.setValue("")
			this.onChanged()
			inputEl.focus()
		})
	}
}

export class MomentFormatComponent extends TextComponent {
	sampleEl: Element = createHtml("span")
	$defaultFormat = ""

	setDefaultFormat(format: string): this {
		this.$defaultFormat = format
		this.setPlaceholder(format)
		this.updateSample()
		return this
	}

	setSampleEl(element: Element): this {
		this.sampleEl = element
		this.updateSample()
		return this
	}

	override setValue(value: string): this {
		super.setValue(value)
		this.updateSample()
		return this
	}

	override onChanged(): void {
		super.onChanged()
		this.updateSample()
	}

	updateSample(): void {
		this.sampleEl.textContent = moment().format(this.getValue() || this.$defaultFormat)
	}
}

export class ToggleComponent extends ValueComponent<boolean> {
	toggleEl: Element
	$input: HTMLInputElement
	$on = false
	$changed: ((value: boolean) => unknown) | null = null

	constructor(containerEl: Element) {
		super()
		this.toggleEl = createHtml("div", "checkbox-container", undefined, containerEl)
		this.$input = createHtml(
			"input",
			{ type: "checkbox", attr: { tabindex: 0 } },
			undefined,
			this.toggleEl,
		) as HTMLInputElement
		this.toggleEl.addEventListener("click", (event) => {
			event.preventDefault()
			this.onClick()
		})
	}

	getValue(): boolean {
		return this.$on
	}

	setValue(on: boolean): this {
		const next = Boolean(on)
		const changed = next !== this.$on
		this.$on = next
		this.$input.checked = next
		this.toggleEl.classList.toggle("is-enabled", next)
		if (changed) this.$changed?.(next)
		return this
	}

	override setDisabled(disabled: boolean): this {
		this.toggleEl.classList.toggle("is-disabled", disabled)
		this.$input.disabled = disabled
		return super.setDisabled(disabled)
	}

	setTooltip(tooltip: string, options?: TooltipOptions): this {
		setTooltip(this.toggleEl, tooltip, options)
		return this
	}

	onClick(): void {
		if (!this.disabled) this.setValue(!this.$on)
	}

	onChange(callback: (value: boolean) => unknown): this {
		this.$changed = callback
		return this
	}
}

export class DropdownComponent extends ElementComponent<string> {
	selectEl: HTMLSelectElement

	constructor(containerEl: Element) {
		super()
		this.selectEl = createHtml(
			"select",
			"dropdown",
			undefined,
			containerEl,
		) as unknown as HTMLSelectElement
		this.selectEl.addEventListener("change", () => this.$changed?.(this.getValue()))
	}

	get $element(): FormElement {
		return this.selectEl
	}

	addOption(value: string, display: string): this {
		createHtml("option", { text: `${display}`, attr: { value } }, undefined, this.selectEl)
		return this
	}

	addOptions(options: Record<string, string>): this {
		for (const [value, display] of Object.entries(options)) this.addOption(value, display)
		return this
	}

	getValue(): string {
		return this.selectEl.value
	}

	setValue(value: string): this {
		this.selectEl.value = value
		return this
	}
}

export class SliderComponent extends ElementComponent<number> {
	sliderEl: HTMLInputElement
	$instant = false
	$format: ((value: number) => string) | null = null

	constructor(containerEl: Element) {
		super()
		this.sliderEl = createHtml(
			"input",
			{ cls: "slider", type: "range" },
			undefined,
			containerEl,
		) as HTMLInputElement
		this.sliderEl.addEventListener("input", () => {
			this.$describe()
			if (this.$instant) this.$changed?.(this.getValue())
		})
		this.sliderEl.addEventListener("change", () => {
			if (!this.$instant) this.$changed?.(this.getValue())
		})
	}

	get $element(): FormElement {
		return this.sliderEl
	}

	setInstant(instant: boolean): this {
		this.$instant = instant
		return this
	}

	setLimits(min: number | null, max: number | null, step: number | "any"): this {
		const value = this.getValue()
		if (min !== null) this.sliderEl.setAttribute("min", min)
		if (max !== null) this.sliderEl.setAttribute("max", max)
		this.sliderEl.setAttribute("step", step)
		return this.setValue(value)
	}

	getValue(): number {
		return this.sliderEl.valueAsNumber
	}

	setValue(value: number): this {
		this.sliderEl.value = `${value}`
		this.$describe()
		return this
	}

	getValuePretty(): string {
		return this.$format ? this.$format(this.getValue()) : `${this.getValue()}`
	}

	setDisplayFormat(format: (value: number) => string): this {
		this.$format = format
		return this
	}

	setDynamicTooltip(): this {
		this.sliderEl.setAttribute("data-tooltip-dynamic", "")
		this.$describe()
		return this
	}

	showTooltip(): void {
		this.$describe()
	}

	$describe(): void {
		if (this.sliderEl.hasAttribute("data-tooltip-dynamic")) {
			setTooltip(this.sliderEl, this.getValuePretty())
		}
	}
}

export class ProgressBarComponent extends ValueComponent<number> {
	progressBar: Element
	$line: HTMLElement
	$value = 0

	constructor(containerEl: Element) {
		super()
		this.progressBar = createHtml("div", "setting-progress-bar", undefined, containerEl)
		this.$line = createHtml(
			"div",
			"setting-progress-bar-inner",
			undefined,
			this.progressBar,
		) as HTMLElement
	}

	getValue(): number {
		return this.$value
	}

	setValue(value: number): this {
		this.$value = Math.min(Math.max(value, 0), 100)
		this.$line.style.setProperty("width", `${this.$value}%`)
		return this
	}
}

interface RGB {
	r: number
	g: number
	b: number
}

interface HSL {
	h: number
	s: number
	l: number
}

function hexToRgb(hex: string): RGB {
	const value = Number.parseInt(hex.slice(1), 16) || 0
	return { r: (value >> 16) & 255, g: (value >> 8) & 255, b: value & 255 }
}

function rgbToHex({ r, g, b }: RGB): string {
	const channel = (value: number) =>
		Math.min(Math.max(Math.round(value), 0), 255)
			.toString(16)
			.padStart(2, "0")
	return `#${channel(r)}${channel(g)}${channel(b)}`
}

function rgbToHsl({ r, g, b }: RGB): HSL {
	const [red, green, blue] = [r / 255, g / 255, b / 255]
	const max = Math.max(red, green, blue)
	const min = Math.min(red, green, blue)
	const chroma = max - min
	const l = (max + min) / 2
	if (chroma === 0) return { h: 0, s: 0, l: Math.round(l * 100) }
	const s = chroma / (1 - Math.abs(2 * l - 1))
	let h = (red - green) / chroma + 4
	if (max === red) h = ((green - blue) / chroma + 6) % 6
	else if (max === green) h = (blue - red) / chroma + 2
	return { h: Math.round(h * 60), s: Math.round(s * 100), l: Math.round(l * 100) }
}

function hslToRgb({ h, s, l }: HSL): RGB {
	const lightness = l / 100
	const amplitude = (s / 100) * Math.min(lightness, 1 - lightness)
	const channel = (offset: number) => {
		const k = (offset + h / 30) % 12
		return 255 * (lightness - amplitude * Math.max(-1, Math.min(k - 3, 9 - k, 1)))
	}
	return { r: channel(0), g: channel(8), b: channel(4) }
}

export class ColorComponent extends ElementComponent<string> {
	colorPickerEl: HTMLInputElement

	constructor(containerEl: Element) {
		super()
		this.colorPickerEl = createHtml(
			"input",
			{ type: "color" },
			undefined,
			containerEl,
		) as HTMLInputElement
		this.colorPickerEl.addEventListener("input", () => this.$changed?.(this.getValue()))
	}

	get $element(): FormElement {
		return this.colorPickerEl
	}

	getValue(): string {
		return this.colorPickerEl.value
	}

	setValue(value: string): this {
		this.colorPickerEl.value = value
		return this
	}

	getValueRgb(): RGB {
		return hexToRgb(this.getValue())
	}

	setValueRgb(rgb: RGB): this {
		return this.setValue(rgbToHex(rgb))
	}

	getValueHsl(): HSL {
		return rgbToHsl(this.getValueRgb())
	}

	setValueHsl(hsl: HSL): this {
		return this.setValueRgb(hslToRgb(hsl))
	}
}

export class ButtonComponent extends BaseComponent {
	buttonEl: HTMLButtonElement

	constructor(containerEl: Element) {
		super()
		this.buttonEl = createHtml(
			"button",
			undefined,
			undefined,
			containerEl,
		) as unknown as HTMLButtonElement
	}

	override setDisabled(disabled: boolean): this {
		this.buttonEl.disabled = disabled
		return super.setDisabled(disabled)
	}

	setCta(): this {
		return this.setClass("mod-cta")
	}

	removeCta(): this {
		this.buttonEl.classList.remove("mod-cta")
		return this
	}

	setWarning(): this {
		return this.setClass("mod-warning")
	}

	setDestructive(): this {
		return this.setClass("mod-destructive")
	}

	removeDestructive(): this {
		this.buttonEl.classList.remove("mod-destructive")
		return this
	}

	setTooltip(tooltip: string, options?: TooltipOptions): this {
		setTooltip(this.buttonEl, tooltip, options)
		return this
	}

	setButtonText(text: string): this {
		this.buttonEl.textContent = text
		return this
	}

	setIcon(icon: string): this {
		this.buttonEl.classList.add("clickable-icon")
		setIcon(this.buttonEl, icon)
		return this
	}

	setClass(name: string): this {
		this.buttonEl.classList.add(...name.split(/\s+/).filter(Boolean))
		return this
	}

	onClick(callback: (event: MouseEvent) => unknown): this {
		this.buttonEl.addEventListener("click", callback as never)
		return this
	}
}

export class ExtraButtonComponent extends BaseComponent {
	extraSettingsEl: Element
	$clicked: (() => unknown) | null = null

	constructor(containerEl: Element) {
		super()
		this.extraSettingsEl = createHtml(
			"div",
			"clickable-icon extra-setting-button",
			undefined,
			containerEl,
		)
		this.setIcon("settings")
		this.extraSettingsEl.addEventListener("click", () => {
			if (!this.disabled) this.$clicked?.()
		})
	}

	override setDisabled(disabled: boolean): this {
		this.extraSettingsEl.classList.toggle("is-disabled", disabled)
		return super.setDisabled(disabled)
	}

	setTooltip(tooltip: string, options?: TooltipOptions): this {
		setTooltip(this.extraSettingsEl, tooltip, options)
		return this
	}

	setIcon(icon: string): this {
		setIcon(this.extraSettingsEl, icon)
		return this
	}

	onClick(callback: () => unknown): this {
		this.$clicked = callback
		return this
	}
}

export class DisplayValueComponent {
	valueEl: Element

	constructor(containerEl: Element) {
		this.valueEl = createHtml("span", "setting-display-value", undefined, containerEl)
	}

	setValue(value: string | null): this {
		this.valueEl.textContent = value ?? ""
		return this
	}

	setStatus(status: "warning" | null): this {
		this.valueEl.classList.toggle("mod-warning", status === "warning")
		return this
	}
}

export function displayTooltip(element: Element, content: Content, options?: TooltipOptions): void {
	if (content instanceof DocumentFragment) {
		reportMissing("displayTooltip with a DocumentFragment")
		setTooltip(element, content.textContent ?? "", options)
	} else setTooltip(element, content, options)
}
