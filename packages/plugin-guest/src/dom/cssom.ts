import { DOMException } from "./exception"
import { markSheet } from "./mutations"
import { CSSStyleDeclaration } from "./style"

interface Statement {
	prelude: string
	/** The text between the braces. `null` when the statement ends at a semicolon. */
	body: string | null
}

/** Splits CSS at the semicolons and blocks of its outermost level. */
function splitStatements(source: string): Statement[] {
	const text = source.replace(
		/("(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*')|\/\*[\s\S]*?\*\//g,
		"$1",
	)
	const statements: Statement[] = []
	let start = 0
	let bodyStart = 0
	let braces = 0
	let parentheses = 0
	let quote = ""
	const add = (end: number, body: string | null) => {
		const prelude = text.slice(start, end).trim()
		if (prelude || body !== null) statements.push({ prelude, body })
	}
	for (let index = 0; index < text.length; index++) {
		const character = text[index] as string
		if (character === "\\") index++
		else if (quote) {
			if (character === quote) quote = ""
		} else if (character === '"' || character === "'") quote = character
		else if (character === "(") parentheses++
		else if (character === ")") parentheses = Math.max(0, parentheses - 1)
		else if (parentheses > 0) continue
		else if (character === "{") {
			if (braces++ === 0) bodyStart = index
		} else if (character === "}") {
			if (braces > 0 && --braces === 0) {
				add(bodyStart, text.slice(bodyStart + 1, index))
				start = index + 1
			}
		} else if (character === ";" && braces === 0) {
			add(index, null)
			start = index + 1
		}
	}
	if (braces > 0) add(bodyStart, text.slice(bodyStart + 1))
	else add(text.length, null)
	return statements
}

export class CSSRuleList extends Array<CSSRule> {
	static get [Symbol.species]() {
		return Array
	}

	item(index: number): CSSRule | null {
		return this[index] ?? null
	}
}

/** What holds rules: a sheet, or a rule around other rules. */
interface RuleOwner {
	readonly $sheet: CSSStyleSheet | null
	$edited(): void
}

export class CSSRule implements RuleOwner {
	static readonly STYLE_RULE = 1
	static readonly IMPORT_RULE = 3
	static readonly MEDIA_RULE = 4
	static readonly FONT_FACE_RULE = 5
	static readonly KEYFRAMES_RULE = 7
	static readonly KEYFRAME_RULE = 8
	static readonly SUPPORTS_RULE = 12

	readonly type: number = 0
	$owner: RuleOwner | null

	constructor(
		readonly $prelude: string,
		readonly $body: string | null,
		owner: RuleOwner,
	) {
		this.$owner = owner
	}

	get $sheet(): CSSStyleSheet | null {
		return this.$owner?.$sheet ?? null
	}

	get parentStyleSheet(): CSSStyleSheet | null {
		return this.$sheet
	}

	get parentRule(): CSSRule | null {
		return this.$owner instanceof CSSRule ? this.$owner : null
	}

	get cssText(): string {
		return this.$body === null ? `${this.$prelude};` : `${this.$prelude} { ${this.$body.trim()} }`
	}

	$edited(): void {
		this.$owner?.$edited()
	}
}

function parseRules(statements: Statement[], owner: RuleOwner): CSSRuleList {
	const rules = new CSSRuleList()
	for (const { prelude, body } of statements) {
		const rule = createRule(prelude, body, owner)
		if (rule) rules.push(rule)
	}
	return rules
}

function insertRule(rules: CSSRuleList, text: string, index: number, owner: RuleOwner): number {
	const parsed = parseRules(splitStatements(`${text}`), owner)
	const [rule] = parsed
	if (!rule || parsed.length > 1) {
		throw new DOMException(`"${text}" is not one CSS rule`, "SyntaxError")
	}
	if (!(index >= 0 && index <= rules.length)) {
		throw new DOMException(`There is no place ${index} in the rules`, "IndexSizeError")
	}
	rules.splice(index, 0, rule)
	owner.$edited()
	return index
}

function deleteRule(rules: CSSRuleList, index: number, owner: RuleOwner): void {
	const rule = rules[index]
	if (!rule) throw new DOMException(`There is no rule ${index}`, "IndexSizeError")
	rules.splice(index, 1)
	rule.$owner = null
	owner.$edited()
}

export class CSSGroupingRule extends CSSRule {
	readonly cssRules: CSSRuleList

	constructor(prelude: string, body: string | null, owner: RuleOwner) {
		super(prelude, body, owner)
		this.cssRules = this.$parse(splitStatements(body ?? ""))
	}

	$parse(statements: Statement[]): CSSRuleList {
		return parseRules(statements, this)
	}

	insertRule(text: string, index = 0): number {
		return insertRule(this.cssRules, text, index, this)
	}

	deleteRule(index: number): void {
		deleteRule(this.cssRules, index, this)
	}

	override get cssText(): string {
		return `${this.$prelude} { ${this.cssRules.map((rule) => rule.cssText).join(" ")} }`
	}
}

export class CSSStyleRule extends CSSGroupingRule {
	override readonly type: number = CSSRule.STYLE_RULE
	declare $style: CSSStyleDeclaration
	#selector: string

	constructor(prelude: string, body: string | null, owner: RuleOwner) {
		super(prelude, body, owner)
		this.#selector = prelude
	}

	override $parse(statements: Statement[]): CSSRuleList {
		const declarations = statements.filter((it) => it.body === null).map((it) => it.prelude)
		this.$style = new CSSStyleDeclaration(declarations.join(";"), () => this.$edited())
		return parseRules(
			statements.filter((it) => it.body !== null),
			this,
		)
	}

	get selectorText(): string {
		return this.#selector
	}

	set selectorText(selector: string) {
		this.#selector = `${selector}`
		this.$edited()
	}

	get style(): CSSStyleDeclaration {
		return this.$style
	}

	set style(text: string) {
		this.$style.cssText = text
	}

	override get cssText(): string {
		const nested = this.cssRules.map((rule) => rule.cssText)
		return `${this.#selector} { ${[this.$style.cssText, ...nested].filter(Boolean).join(" ")} }`
	}
}

export class CSSConditionRule extends CSSGroupingRule {
	get conditionText(): string {
		return this.$prelude.replace(/^@[\w-]+\s*/, "")
	}
}

export class CSSMediaRule extends CSSConditionRule {
	override readonly type: number = CSSRule.MEDIA_RULE

	get media(): { mediaText: string } {
		return { mediaText: this.conditionText }
	}
}

export class CSSSupportsRule extends CSSConditionRule {
	override readonly type: number = CSSRule.SUPPORTS_RULE
}

export class CSSContainerRule extends CSSConditionRule {}

export class CSSLayerBlockRule extends CSSGroupingRule {
	get name(): string {
		return this.$prelude.replace(/^@layer\s*/i, "")
	}
}

export class CSSKeyframeRule extends CSSRule {
	override readonly type: number = CSSRule.KEYFRAME_RULE
	readonly style: CSSStyleDeclaration

	constructor(prelude: string, body: string | null, owner: RuleOwner) {
		super(prelude, body, owner)
		this.style = new CSSStyleDeclaration(body ?? "", () => this.$edited())
	}

	get keyText(): string {
		return this.$prelude
	}

	override get cssText(): string {
		return `${this.$prelude} { ${this.style.cssText} }`
	}
}

export class CSSKeyframesRule extends CSSGroupingRule {
	override readonly type: number = CSSRule.KEYFRAMES_RULE

	override $parse(statements: Statement[]): CSSRuleList {
		const rules = new CSSRuleList()
		for (const { prelude, body } of statements) {
			if (body !== null) rules.push(new CSSKeyframeRule(prelude, body, this))
		}
		return rules
	}

	get name(): string {
		return this.$prelude.replace(/^@[\w-]+\s*/, "")
	}
}

export class CSSFontFaceRule extends CSSRule {
	override readonly type: number = CSSRule.FONT_FACE_RULE
	readonly style: CSSStyleDeclaration

	constructor(prelude: string, body: string | null, owner: RuleOwner) {
		super(prelude, body, owner)
		this.style = new CSSStyleDeclaration(body ?? "", () => this.$edited())
	}

	override get cssText(): string {
		return `@font-face { ${this.style.cssText} }`
	}
}

export class CSSImportRule extends CSSRule {
	override readonly type: number = CSSRule.IMPORT_RULE

	get href(): string {
		return /^@import\s+(?:url\(\s*)?["']?([^"')\s]+)/i.exec(this.$prelude)?.[1] ?? ""
	}
}

type RuleClass = new (prelude: string, body: string | null, owner: RuleOwner) => CSSRule

const blockRules: Record<string, RuleClass> = {
	media: CSSMediaRule,
	supports: CSSSupportsRule,
	container: CSSContainerRule,
	layer: CSSLayerBlockRule,
	keyframes: CSSKeyframesRule,
	"-webkit-keyframes": CSSKeyframesRule,
	"font-face": CSSFontFaceRule,
}

function createRule(prelude: string, body: string | null, owner: RuleOwner): CSSRule | null {
	const name = /^@([\w-]+)/.exec(prelude)?.[1]?.toLowerCase()
	if (!name) return body === null || !prelude ? null : new CSSStyleRule(prelude, body, owner)
	if (body === null) return new (name === "import" ? CSSImportRule : CSSRule)(prelude, body, owner)
	const RuleType = Object.hasOwn(blockRules, name) ? (blockRules[name] as RuleClass) : CSSRule
	return new RuleType(prelude, body, owner)
}

/** What a sheet belongs to: its `<style>` element, or the documents that adopted it. */
export interface SheetUser {
	readonly $id: number
	readonly $connected: boolean
	/** The text that the host draws with instead of the element's own, or `null` for that one. */
	$sheetText(): string | null
}

export class CSSStyleSheet implements RuleOwner {
	readonly type = "text/css"
	readonly href = null
	readonly parentStyleSheet = null
	readonly ownerRule = null
	readonly $users = new Set<SheetUser>()
	#source: string
	#rules: CSSRuleList | null = null
	#isEdited = false
	#disabled: boolean

	constructor(
		options: { disabled?: boolean } = {},
		source = "",
		readonly ownerNode: SheetUser | null = null,
	) {
		this.#source = source
		this.#disabled = options.disabled ?? false
		if (ownerNode) this.$users.add(ownerNode)
	}

	get $sheet(): CSSStyleSheet {
		return this
	}

	get cssRules(): CSSRuleList {
		this.#rules ??= parseRules(splitStatements(this.#source), this)
		return this.#rules
	}

	get rules(): CSSRuleList {
		return this.cssRules
	}

	get title(): string | null {
		return (this.ownerNode as { title?: string } | null)?.title || null
	}

	get media(): { mediaText: string } {
		return { mediaText: (this.ownerNode as { media?: string } | null)?.media ?? "" }
	}

	get disabled(): boolean {
		return this.#disabled
	}

	set disabled(disabled: boolean) {
		this.#disabled = Boolean(disabled)
		this.#notify()
	}

	insertRule(text: string, index = 0): number {
		return insertRule(this.cssRules, text, index, this)
	}

	deleteRule(index: number): void {
		deleteRule(this.cssRules, index, this)
	}

	addRule(selector: string, style: string, index = this.cssRules.length): number {
		this.insertRule(`${selector} { ${style} }`, index)
		return -1
	}

	removeRule(index = 0): void {
		this.deleteRule(index)
	}

	replaceSync(text: string): void {
		if (this.ownerNode) {
			throw new DOMException("Only a constructed sheet can be replaced", "NotAllowedError")
		}
		this.#source = `${text}`
		this.#rules = null
		this.#isEdited = false
		this.#notify()
	}

	async replace(text: string): Promise<this> {
		this.replaceSync(text)
		return this
	}

	/** `null` when an element's sheet is still what the element says. */
	$override(): string | null {
		return this.#disabled || this.#isEdited ? this.$text() : null
	}

	$text(): string {
		if (this.#disabled) return ""
		if (!this.#isEdited) return this.#source
		return this.cssRules.map((rule) => rule.cssText).join("\n")
	}

	$edited(): void {
		this.#isEdited = true
		this.#notify()
	}

	#notify(): void {
		for (const user of this.$users) markSheet(user)
	}
}

export class StyleSheetList extends Array<CSSStyleSheet> {
	static get [Symbol.species]() {
		return Array
	}

	item(index: number): CSSStyleSheet | null {
		return this[index] ?? null
	}
}

let readHostSheets: () => CSSStyleSheet[] = () => []

export function setHostSheets(read: () => CSSStyleSheet[]): void {
	readHostSheets = read
}

/** The application's and the theme's sheets come first, as in Obsidian. */
export function listSheets(own: CSSStyleSheet[]): StyleSheetList {
	return StyleSheetList.from([...readHostSheets(), ...own]) as StyleSheetList
}
