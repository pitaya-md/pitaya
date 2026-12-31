import { nameApi, reportMissing } from "../missing"
import { Events } from "./component"

/** Obsidian's core plugins whose shape is known from how published plugins ask for them. */
const corePlugins = [
	"backlink",
	"bases",
	"bookmarks",
	"canvas",
	"command-palette",
	"daily-notes",
	"file-explorer",
	"global-search",
	"graph",
	"outline",
	"page-preview",
	"starred",
	"switcher",
	"tag-pane",
	"templates",
	"webviewer",
	"workspaces",
]

class CorePluginInstance extends Events {
	readonly options: Record<string, unknown> = {}
}

class BookmarksInstance extends CorePluginInstance {
	getBookmarks(): never[] {
		return []
	}
}

class CorePlugin {
	readonly enabled = false
	readonly instance: CorePluginInstance

	constructor(readonly id: string) {
		this.instance = id === "bookmarks" ? new BookmarksInstance() : new CorePluginInstance()
		nameApi(this.instance, `app.internalPlugins.plugins["${id}"].instance`)
	}
}

/**
 * Undocumented. Pitaya has none of Obsidian's core plugins, so each reads as one that the user
 * turned off, which plugins have to expect. Asking for one is still reported.
 */
export class InternalPlugins {
	readonly plugins: Record<string, CorePlugin | undefined> = new Proxy(
		Object.fromEntries(corePlugins.map((id) => [id, new CorePlugin(id)])),
		{
			get(target, id) {
				if (typeof id === "string") reportMissing(`app.internalPlugins.plugins["${id}"]`)
				return Reflect.get(target, id)
			},
		},
	)

	getPluginById(id: string): CorePlugin | null {
		return this.plugins[id] ?? null
	}

	getEnabledPluginById(id: string): null {
		reportMissing(`app.internalPlugins.plugins["${id}"]`)
		return null
	}
}
