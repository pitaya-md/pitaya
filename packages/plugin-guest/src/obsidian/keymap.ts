import { type KeyboardEvent, MouseEvent, TouchEvent } from "../dom/events"

export type Modifier = "Mod" | "Ctrl" | "Meta" | "Shift" | "Alt"

export interface KeymapContext {
	modifiers: string | null
	key: string | null
	vkey: string
}

export type KeymapEventListener = (event: KeyboardEvent, context: KeymapContext) => unknown

export interface KeymapEventHandler {
	scope: Scope
	modifiers: string | null
	key: string | null
	func: KeymapEventListener
}

interface ModifierState {
	ctrlKey: boolean
	metaKey: boolean
	shiftKey: boolean
	altKey: boolean
}

let usesCommandKey = false

export function setCommandKey(command: boolean): void {
	usesCommandKey = command
}

function compileModifiers(modifiers: readonly Modifier[]): string {
	return modifiers
		.map((modifier) => (modifier === "Mod" ? (usesCommandKey ? "Meta" : "Ctrl") : modifier))
		.sort()
		.join(",")
}

function activeModifiers(event: ModifierState): string {
	const active: Modifier[] = []
	if (event.altKey) active.push("Alt")
	if (event.ctrlKey) active.push("Ctrl")
	if (event.metaKey) active.push("Meta")
	if (event.shiftKey) active.push("Shift")
	return active.join(",")
}

export class Scope {
	readonly parent: Scope | undefined
	readonly keys: KeymapEventHandler[] = []

	constructor(parent?: Scope) {
		this.parent = parent
	}

	register(
		modifiers: Modifier[] | null,
		key: string | null,
		func: KeymapEventListener,
	): KeymapEventHandler {
		const handler: KeymapEventHandler = {
			scope: this,
			modifiers: modifiers && compileModifiers(modifiers),
			key,
			func,
		}
		this.keys.push(handler)
		return handler
	}

	unregister(handler: KeymapEventHandler): void {
		const index = this.keys.indexOf(handler)
		if (index !== -1) this.keys.splice(index, 1)
	}

	$handle(event: KeyboardEvent): unknown {
		const modifiers = activeModifiers(event)
		for (const handler of [...this.keys]) {
			if (handler.modifiers !== null && handler.modifiers !== modifiers) continue
			if (handler.key !== null && handler.key.toLowerCase() !== event.key.toLowerCase()) continue
			const result = handler.func(event, { modifiers, key: event.key, vkey: event.key })
			if (result !== undefined) return result
		}
		return this.parent?.$handle(event)
	}
}

export class Keymap {
	readonly $scopes: Scope[] = []

	constructor(root: Scope) {
		this.$scopes.push(root)
	}

	pushScope(scope: Scope): void {
		this.popScope(scope)
		this.$scopes.push(scope)
	}

	popScope(scope: Scope): void {
		const index = this.$scopes.indexOf(scope)
		if (index > 0) this.$scopes.splice(index, 1)
	}

	$dispatch(event: KeyboardEvent): void {
		const scope = this.$scopes[this.$scopes.length - 1]
		if (scope?.$handle(event) === false) {
			event.preventDefault()
			event.stopPropagation()
		}
	}

	static isModifier(event: ModifierState, modifier: Modifier): boolean {
		switch (modifier) {
			case "Mod":
				return usesCommandKey ? event.metaKey : event.ctrlKey
			case "Ctrl":
				return event.ctrlKey
			case "Meta":
				return event.metaKey
			case "Shift":
				return event.shiftKey
			case "Alt":
				return event.altKey
		}
	}

	static isModEvent(event?: ModifierState | null): "tab" | "split" | "window" | boolean {
		if (!event) return false
		if (event instanceof MouseEvent && event.button === 1) return "tab"
		if (event instanceof TouchEvent || !Keymap.isModifier(event, "Mod")) return false
		if (!event.altKey) return "tab"
		return event.shiftKey ? "window" : "split"
	}
}
