import type { HostClient } from "../client"
import { defineEventHandlers, ErrorEvent, EventTarget, MessageEvent } from "../dom/events"
import { DOMException } from "../dom/exception"
import type { GuestFailure, HostMessage } from "../host"
import { reportMissing } from "../missing"
import { deserialize, serializeMessage, type TransferOptions } from "./clone"
import { type createFetch, isLocalUrl } from "./fetch"
import { objectForUrl } from "./url"

interface WorkerOptions {
	name?: string
	type?: "classic" | "module"
}

const moduleSyntax = /^\s*(import|export)\b/m

type WorkerMessage = Extract<HostMessage, { type: "message" | "worker-failed" | "worker-stopped" }>

export interface Workers {
	Worker: unknown
	/** What the host says about the workers. */
	receive(message: WorkerMessage, body: ArrayBuffer | undefined): void
}

export function createWorkers(client: HostClient, fetch: ReturnType<typeof createFetch>): Workers {
	const running = new Map<number, Worker>()
	let nextId = 1

	class Worker extends EventTarget {
		readonly $id = nextId++
		/** Messages wait here until the script is read. */
		$waiting: ArrayBuffer[] | null = []

		constructor(url: unknown, { name = "", type = "classic" }: WorkerOptions = {}) {
			super()
			const address = `${url}`
			if (!isLocalUrl(address)) {
				throw new DOMException(`"${address}" belongs to another origin`, "SecurityError")
			}
			running.set(this.$id, this)
			const start = (source: string): void => {
				if (type === "module" && moduleSyntax.test(source)) {
					reportMissing("Worker (a script with import or export)")
				}
				client.query({ type: "worker.start", id: this.$id, url: address, name, source })
				const waiting = this.$waiting ?? []
				this.$waiting = null
				for (const data of waiting) client.host.postMessage(this.$id, data)
			}
			const object = objectForUrl(address)
			if (object) start(new TextDecoder().decode(object.$bytes))
			else {
				fetch(address)
					.then((response) => response.text())
					.then((source) => running.has(this.$id) && start(source))
					.catch((error: unknown) => {
						running.delete(this.$id)
						this.dispatchEvent(new ErrorEvent("error", { message: `${error}`, filename: address }))
					})
			}
		}

		postMessage(value: unknown, options?: Iterable<unknown> | TransferOptions): void {
			const data = serializeMessage(value, options)
			if (this.$waiting) this.$waiting.push(data)
			else if (running.has(this.$id)) client.host.postMessage(this.$id, data)
		}

		terminate(): void {
			if (!running.delete(this.$id) || this.$waiting) return
			client.query({ type: "worker.terminate", id: this.$id })
		}

		$fail(failure: GuestFailure): void {
			const event = new ErrorEvent("error", {
				message: `${failure.name}: ${failure.message}`,
				cancelable: true,
			})
			if (this.dispatchEvent(event)) client.emit({ type: "error", failure })
		}
	}
	defineEventHandlers(Worker.prototype, ["message", "messageerror", "error"])

	return {
		Worker,
		receive(message: WorkerMessage, body: ArrayBuffer | undefined): void {
			const worker = running.get(message.type === "message" ? message.from : message.id)
			if (!worker) return
			switch (message.type) {
				case "message":
					if (body) worker.dispatchEvent(new MessageEvent("message", { data: deserialize(body) }))
					return
				case "worker-failed":
					worker.$fail(message.failure)
					return
				case "worker-stopped":
					running.delete(worker.$id)
					if (message.reason === null) return
					worker.$fail({
						name: "Error",
						message: `The worker stopped: ${message.reason}`,
						stack: null,
						missingApi: null,
					})
			}
		},
	}
}
