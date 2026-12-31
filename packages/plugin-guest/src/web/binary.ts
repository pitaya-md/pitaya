const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

export function toBytes(data: ArrayBuffer | ArrayBufferView): Uint8Array<ArrayBuffer> {
	if (ArrayBuffer.isView(data)) {
		return new Uint8Array(data.buffer as ArrayBuffer, data.byteOffset, data.byteLength)
	}
	return new Uint8Array(data)
}

export function toArrayBuffer(data: ArrayBuffer | ArrayBufferView): ArrayBuffer {
	if (data instanceof ArrayBuffer) return data
	return toBytes(data).slice().buffer
}

export function encodeBase64(data: ArrayBuffer | ArrayBufferView): string {
	const bytes = toBytes(data)
	const parts: string[] = []
	for (let index = 0; index < bytes.length; index += 3) {
		const first = bytes[index] as number
		const second = bytes[index + 1]
		const third = bytes[index + 2]
		parts.push(
			alphabet.charAt(first >> 2) +
				alphabet.charAt(((first & 3) << 4) | ((second ?? 0) >> 4)) +
				(second === undefined ? "=" : alphabet.charAt(((second & 15) << 2) | ((third ?? 0) >> 6))) +
				(third === undefined ? "=" : alphabet.charAt(third & 63)),
		)
	}
	return parts.join("")
}

export function decodeBase64(text: string): ArrayBuffer {
	const binary = atob(text)
	const bytes = new Uint8Array(binary.length)
	for (let index = 0; index < binary.length; index++) bytes[index] = binary.charCodeAt(index)
	return bytes.buffer
}

export function encodeHex(data: ArrayBuffer | ArrayBufferView): string {
	let text = ""
	for (const byte of toBytes(data)) text += byte.toString(16).padStart(2, "0")
	return text
}

export function decodeHex(text: string): ArrayBuffer {
	const bytes = new Uint8Array(text.length >> 1)
	for (let index = 0; index < bytes.length; index++) {
		bytes[index] = Number.parseInt(text.slice(index * 2, index * 2 + 2), 16)
	}
	return bytes.buffer
}
