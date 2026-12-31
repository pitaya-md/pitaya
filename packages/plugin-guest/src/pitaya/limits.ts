/** Leaves out what comes after the first ones, so that one plugin does not take over the app. */
export function firstOf<Item>(
	items: readonly Item[],
	most: number,
	kind: string,
	report: (error: unknown) => void,
): readonly Item[] {
	if (items.length <= most) return items
	report(new Error(`Only the first ${most} of ${items.length} ${kind} are used`))
	return items.slice(0, most)
}
