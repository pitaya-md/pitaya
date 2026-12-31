/** Defines a property that is computed when it is first read. */
export function defineLazy(target: object, name: string, load: () => unknown): void {
	const define = (value: unknown) =>
		Object.defineProperty(target, name, { value, configurable: true, writable: true })
	Object.defineProperty(target, name, {
		configurable: true,
		get() {
			const value = load()
			define(value)
			return value
		},
		set: define,
	})
}
