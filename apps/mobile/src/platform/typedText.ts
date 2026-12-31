import { askCore } from "./core"

/** Keeps both texts. Where they changed the same lines, the typed one stays. */
export function joinTypedText(base: string, typed: string, current: string): Promise<string> {
	return askCore((core) => core.joinTypedText(base, typed, current))
}
