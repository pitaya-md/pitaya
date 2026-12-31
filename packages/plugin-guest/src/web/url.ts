import { URL as BaseURL, URLSearchParams } from "whatwg-url-without-unicode"
import type { Blob } from "./blob"

const objects = new Map<string, Blob>()
let nextObject = 1

export class URL extends BaseURL {
	static canParse(url: string, base?: string): boolean {
		try {
			new BaseURL(url, base)
			return true
		} catch {
			return false
		}
	}

	static createObjectURL(blob: Blob): string {
		const url = `blob:app://pitaya.local/${nextObject++}`
		objects.set(url, blob)
		return url
	}

	static revokeObjectURL(url: string): void {
		objects.delete(url)
	}
}

export function objectForUrl(url: string): Blob | null {
	return objects.get(url) ?? null
}

export { URLSearchParams }
