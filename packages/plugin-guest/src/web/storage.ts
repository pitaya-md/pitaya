import type { HostClient } from "../client"

export function createStorage(client: HostClient, prefix: string) {
	const read = (key: string) =>
		client.query<string | null>({ type: "storage.get", key: prefix + key })
	const write = (key: string, value: string | null) =>
		client.query({ type: "storage.set", key: prefix + key, value })
	const keys = () =>
		client
			.query<string[]>({ type: "storage.keys" })
			.filter((key) => key.startsWith(prefix))
			.map((key) => key.slice(prefix.length))
	const methods = {
		getItem: (key: string) => read(`${key}`),
		setItem: (key: string, value: unknown) => void write(`${key}`, `${value}`),
		removeItem: (key: string) => void write(`${key}`, null),
		clear: () => {
			for (const key of keys()) write(key, null)
		},
		key: (index: number) => keys()[index] ?? null,
		get length() {
			return keys().length
		},
	}
	return new Proxy(methods, {
		get(target, key) {
			if (typeof key !== "string" || key in target) return Reflect.get(target, key)
			return read(key) ?? undefined
		},
		set(_, key, value) {
			if (typeof key === "string") write(key, `${value}`)
			return true
		},
		deleteProperty(_, key) {
			if (typeof key === "string") write(key, null)
			return true
		},
	})
}

export function createSessionStorage() {
	const values = new Map<string, string>()
	return {
		getItem: (key: string) => values.get(`${key}`) ?? null,
		setItem: (key: string, value: unknown) => void values.set(`${key}`, `${value}`),
		removeItem: (key: string) => void values.delete(`${key}`),
		clear: () => values.clear(),
		key: (index: number) => [...values.keys()][index] ?? null,
		get length() {
			return values.size
		},
	}
}
