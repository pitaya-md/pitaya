import type { HostClient } from "../client"
import type { HttpReply } from "../web/fetch"

interface RequestUrlParam {
	url: string
	method?: string
	contentType?: string
	body?: string | ArrayBuffer
	headers?: Record<string, string>
	throw?: boolean
}

interface RequestUrlResponse extends HttpReply {
	arrayBuffer: ArrayBuffer
	readonly json: unknown
	readonly text: string
}

interface RequestUrlResponsePromise extends Promise<RequestUrlResponse> {
	arrayBuffer: Promise<ArrayBuffer>
	json: Promise<unknown>
	text: Promise<string>
}

class RequestError extends Error {
	readonly status: number
	readonly headers: Record<string, string>

	constructor({ status, headers }: HttpReply) {
		super(`Request failed, status ${status}`)
		this.status = status
		this.headers = headers
	}
}

function createResponse(reply: HttpReply, body: ArrayBuffer): RequestUrlResponse {
	let text: string | undefined
	return {
		...reply,
		arrayBuffer: body,
		get text() {
			text ??= new TextDecoder().decode(body)
			return text
		},
		get json() {
			return JSON.parse(this.text)
		},
	}
}

export function createNetwork(client: HostClient) {
	async function send(parameters: RequestUrlParam | string): Promise<RequestUrlResponse> {
		const options = typeof parameters === "string" ? { url: parameters } : parameters
		const { url, method = "GET", contentType, body, headers = {} } = options
		const bytes = typeof body === "string" ? new TextEncoder().encode(body).buffer : body
		const { value, body: received } = await client.request<HttpReply>(
			{
				type: "http",
				url,
				method: method.toUpperCase(),
				headers: contentType ? { ...headers, "Content-Type": contentType } : headers,
			},
			bytes,
		)
		if (value.status >= 400 && options.throw !== false) throw new RequestError(value)
		return createResponse(value, received ?? new ArrayBuffer(0))
	}

	function requestUrl(parameters: RequestUrlParam | string): RequestUrlResponsePromise {
		const response = send(parameters)
		const member = <Value>(read: (value: RequestUrlResponse) => Value) => ({
			configurable: true,
			get: () => response.then(read),
		})
		return Object.defineProperties(response, {
			arrayBuffer: member((value) => value.arrayBuffer),
			json: member((value) => value.json),
			text: member((value) => value.text),
		}) as RequestUrlResponsePromise
	}

	return {
		requestUrl,
		request: async (parameters: RequestUrlParam | string) => (await send(parameters)).text,
	}
}
