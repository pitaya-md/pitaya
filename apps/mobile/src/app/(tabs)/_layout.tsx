export { AppTabs as default } from "@/features/navigation/AppTabs"

// `(tags)` is the shortest group name, so a tabs mount with no matching URL opens Tags.
// Notes is the start, and the workspace mounts that way after the start stack closes.
export const unstable_settings = {
	anchor: "(notes)",
}
