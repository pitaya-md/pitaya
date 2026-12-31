import { defineEventHandlers, EventTarget, MessageEvent } from "../dom/events"
import { deserialize, serializeMessage, type TransferOptions } from "./clone"

/** One end of a channel inside this runtime. A port cannot move to a worker. */
export class MessagePort extends EventTarget {
	$other: MessagePort | null = null
	/** Messages wait here until the port starts. */
	$waiting: ArrayBuffer[] | null = []

	postMessage(value: unknown, options?: Iterable<unknown> | TransferOptions): void {
		const data = serializeMessage(value, options)
		const { $other } = this
		if (!$other) return
		if ($other.$waiting) $other.$waiting.push(data)
		else $other.$deliver(data)
	}

	start(): void {
		const waiting = this.$waiting
		this.$waiting = null
		for (const data of waiting ?? []) this.$deliver(data)
	}

	close(): void {
		if (this.$other) this.$other.$other = null
		this.$other = null
	}

	$deliver(data: ArrayBuffer): void {
		setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: deserialize(data) })))
	}
}
defineEventHandlers(MessagePort.prototype, ["message", "messageerror"])

const { get, set } = Object.getOwnPropertyDescriptor(
	MessagePort.prototype,
	"onmessage",
) as PropertyDescriptor
/** Setting `onmessage` starts the port. `addEventListener` does not. */
Object.defineProperty(MessagePort.prototype, "onmessage", {
	configurable: true,
	enumerable: true,
	get,
	set(this: MessagePort, handler: unknown) {
		set?.call(this, handler)
		this.start()
	},
})

export class MessageChannel {
	readonly port1 = new MessagePort()
	readonly port2 = new MessagePort()

	constructor() {
		this.port1.$other = this.port2
		this.port2.$other = this.port1
	}
}
