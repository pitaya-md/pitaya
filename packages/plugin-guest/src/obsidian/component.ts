import type { EventTarget, ListenerOptions } from "../dom/events"

export interface EventRef {
	readonly owner: Events
	readonly name: string
	readonly callback: (...data: never[]) => unknown
	readonly context: unknown
}

let reportEventError: (error: unknown) => void = () => {}

export function setEventErrorReporter(report: (error: unknown) => void): void {
	reportEventError = report
}

export class Events {
	readonly $refs = new Map<string, EventRef[]>()

	on(name: string, callback: (...data: never[]) => unknown, context?: unknown): EventRef {
		const ref: EventRef = { owner: this, name, callback, context }
		const refs = this.$refs.get(name)
		if (refs) refs.push(ref)
		else this.$refs.set(name, [ref])
		return ref
	}

	off(name: string, callback: (...data: never[]) => unknown): void {
		const refs = this.$refs.get(name)
		if (refs) {
			this.$refs.set(
				name,
				refs.filter((ref) => ref.callback !== callback),
			)
		}
	}

	/** Plugins pass the reference of an event that they never registered. */
	offref(ref: EventRef | null | undefined): void {
		if (!ref) return
		const refs = this.$refs.get(ref.name)
		if (refs) {
			this.$refs.set(
				ref.name,
				refs.filter((other) => other !== ref),
			)
		}
	}

	trigger(name: string, ...data: unknown[]): void {
		for (const ref of [...(this.$refs.get(name) ?? [])]) this.tryTrigger(ref, data)
	}

	tryTrigger(ref: EventRef, data: unknown[]): void {
		try {
			ref.callback.apply(ref.context, data as never[])
		} catch (error) {
			reportEventError(error)
		}
	}
}

export class Component {
	_loaded = false
	_children: Component[] = []
	_events: (() => unknown)[] = []

	load(): void | Promise<void> {
		if (this._loaded) return
		this._loaded = true
		const loading = this.onload() as unknown
		for (const child of [...this._children]) child.load()
		if (loading instanceof Promise) return loading as Promise<void>
	}

	onload(): void | Promise<void> {}

	unload(): void {
		if (!this._loaded) return
		this._loaded = false
		while (this._children.length > 0) this._children.pop()?.unload()
		while (this._events.length > 0) {
			try {
				this._events.pop()?.()
			} catch (error) {
				reportEventError(error)
			}
		}
		this.onunload()
	}

	onunload(): void {}

	addChild<Child extends Component>(component: Child): Child {
		this._children.push(component)
		if (this._loaded) component.load()
		return component
	}

	removeChild<Child extends Component>(component: Child): Child {
		const index = this._children.indexOf(component)
		if (index !== -1) {
			this._children.splice(index, 1)
			component.unload()
		}
		return component
	}

	register(callback: () => unknown): void {
		this._events.push(callback)
	}

	registerEvent(ref: EventRef): void {
		this.register(() => ref?.owner.offref(ref))
	}

	registerDomEvent(
		target: EventTarget,
		type: string,
		callback: (event: never) => unknown,
		options?: boolean | ListenerOptions,
	): void {
		target.addEventListener(type, callback as never, options)
		this.register(() => target.removeEventListener(type, callback as never, options))
	}

	registerInterval(id: number): number {
		this.register(() => clearInterval(id))
		return id
	}
}
