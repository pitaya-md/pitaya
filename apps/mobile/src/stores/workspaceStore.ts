import { create } from "zustand"
import { devtools } from "zustand/middleware"
import { immer } from "zustand/middleware/immer"

import { noteCache } from "@/notes/noteCache"
import {
	EMPTY_NAVIGATION_HISTORY,
	type NavigationDirection,
	type NavigationHistory,
	pushNavigationPath,
	renameNavigationPaths,
	stepNavigationHistory,
} from "@/utils/navigationHistory"
import { getNoteTitle, isPathOrDescendant, isPdfPath, replacePathPrefix } from "@/utils/paths"

export interface Tab {
	id: string
	filePath: string
	title: string
	isPinned: boolean
	isDirty: boolean
	lastAccessed: number
}

export interface RecentlyClosed {
	filePath: string
	title: string
}

interface WorkspaceData {
	tabs: Tab[]
	activeTabId: string | null
	mruOrder: string[]
	recentlyClosed: RecentlyClosed[]
	navigation: NavigationHistory
}

export interface WorkspaceState extends WorkspaceData {
	openTab: (filePath: string, options?: { reuseActive?: boolean }) => void
	closeTab: (tabId: string) => void
	closeTabsByPath: (filePath: string) => void
	closeOtherTabs: (tabId: string, scope?: "others" | "right") => void
	navigateHistory: (direction: NavigationDirection) => void
	updateTabPath: (oldPath: string, newPath: string) => void
	activateTab: (tabId: string) => void
	pinTab: (tabId: string) => void
	markTabDirty: (tabId: string, dirty: boolean) => void
	navigateMRU: (delta: 1 | -1) => void
	reopenLastClosed: () => void
	reset: () => void
}

const MAX_RECENT_CLOSED = 10

export function getActiveTab(state: Pick<WorkspaceState, "tabs" | "activeTabId">): Tab | null {
	return state.tabs.find((tab) => tab.id === state.activeTabId) ?? null
}

export function getRecentFilePaths(
	tabs: readonly Tab[],
	recentlyClosed: readonly RecentlyClosed[],
	limit = 15,
): string[] {
	const openTabs = [...tabs].sort((a, b) => b.lastAccessed - a.lastAccessed)
	const paths = new Set([...openTabs, ...recentlyClosed].map(({ filePath }) => filePath))
	return Array.from(paths).slice(0, limit)
}

const buildInitialState = (): WorkspaceData => ({
	tabs: [],
	activeTabId: null,
	mruOrder: [],
	recentlyClosed: [],
	navigation: EMPTY_NAVIGATION_HISTORY,
})

let restoringNavigation = false

function showTab(state: WorkspaceData, tab: Tab): void {
	tab.lastAccessed = Date.now()
	state.activeTabId = tab.id
	state.mruOrder = [tab.id, ...state.mruOrder.filter((id) => id !== tab.id)]
	if (!restoringNavigation) state.navigation = pushNavigationPath(state.navigation, tab.filePath)
}

export const useWorkspaceStore = create<WorkspaceState>()(
	devtools(
		immer((set, get) => ({
			...buildInitialState(),

			openTab: (filePath, options) => {
				const existing = get().tabs.find((tab) => tab.filePath === filePath)
				if (existing) {
					get().activateTab(existing.id)
					return
				}

				const activeTab = getActiveTab(get())
				const reusableTab =
					options?.reuseActive && activeTab && !activeTab.isPinned ? activeTab : null
				if (!isPdfPath(filePath)) noteCache.openTab(filePath)
				if (reusableTab && !isPdfPath(reusableTab.filePath)) {
					void noteCache.closeTab(reusableTab.filePath)
				}

				const nextTab: Tab = {
					id: reusableTab?.id ?? crypto.randomUUID(),
					filePath,
					title: getNoteTitle(filePath),
					isPinned: false,
					isDirty: false,
					lastAccessed: 0,
				}
				set((s) => {
					const index = s.tabs.findIndex((tab) => tab.id === nextTab.id)
					if (index === -1) s.tabs.push(nextTab)
					else s.tabs[index] = nextTab
					showTab(s, s.tabs[index === -1 ? s.tabs.length - 1 : index])
				})
			},

			closeTab: (tabId) => {
				const { tabs, activeTabId, mruOrder } = get()
				const tabIndex = tabs.findIndex((tab) => tab.id === tabId)
				const tab = tabs[tabIndex]
				if (!tab || tab.isPinned) return

				if (!isPdfPath(tab.filePath)) void noteCache.closeTab(tab.filePath)

				const remainingTabs = tabs.filter((candidate) => candidate.id !== tabId)
				const remainingOrder = mruOrder.filter((id) => id !== tabId)
				const nextTabId =
					remainingOrder[0] ??
					remainingTabs[Math.min(tabIndex, remainingTabs.length - 1)]?.id ??
					null
				set((s) => {
					s.tabs = remainingTabs
					s.mruOrder = remainingOrder
					if (activeTabId === tabId) s.activeTabId = nextTabId
					s.recentlyClosed = [
						{ filePath: tab.filePath, title: tab.title },
						...s.recentlyClosed.slice(0, MAX_RECENT_CLOSED - 1),
					]
				})
			},

			closeTabsByPath: (filePath) => {
				for (const tab of get().tabs) {
					if (isPathOrDescendant(tab.filePath, filePath)) get().closeTab(tab.id)
				}
			},

			closeOtherTabs: (tabId, scope = "others") => {
				const { tabs } = get()
				const targetIndex = tabs.findIndex((tab) => tab.id === tabId)
				if (targetIndex === -1) return
				for (const [index, tab] of tabs.entries()) {
					if (index !== targetIndex && (scope === "others" || index > targetIndex)) {
						get().closeTab(tab.id)
					}
				}
			},

			navigateHistory: (direction) => {
				const step = stepNavigationHistory(get().navigation, direction)
				if (!step) return
				restoringNavigation = true
				try {
					get().openTab(step.filePath, { reuseActive: true })
				} finally {
					restoringNavigation = false
				}
				set((s) => {
					s.navigation = step.history
				})
			},

			updateTabPath: (oldPath, newPath) => {
				set((s) => {
					s.navigation = renameNavigationPaths(s.navigation, (filePath) =>
						replacePathPrefix(filePath, oldPath, newPath),
					)
					for (const tab of s.tabs) {
						const nextPath = replacePathPrefix(tab.filePath, oldPath, newPath)
						if (!nextPath) continue
						tab.filePath = nextPath
						tab.title = getNoteTitle(nextPath)
					}
				})
			},

			activateTab: (tabId) => {
				set((s) => {
					const tab = s.tabs.find((candidate) => candidate.id === tabId)
					if (tab) showTab(s, tab)
				})
			},

			pinTab: (tabId) => {
				set((s) => {
					const tab = s.tabs.find((candidate) => candidate.id === tabId)
					if (tab) tab.isPinned = !tab.isPinned
				})
			},

			markTabDirty: (tabId, dirty) => {
				set((s) => {
					const tab = s.tabs.find((candidate) => candidate.id === tabId)
					if (tab) tab.isDirty = dirty
				})
			},

			navigateMRU: (delta) => {
				const { mruOrder, activeTabId } = get()
				if (!activeTabId) return
				const nextIndex = mruOrder.indexOf(activeTabId) + delta
				const nextTabId = mruOrder[(nextIndex + mruOrder.length) % mruOrder.length]
				if (nextTabId) get().activateTab(nextTabId)
			},

			reopenLastClosed: () => {
				const [last] = get().recentlyClosed
				if (!last) return
				set((s) => {
					s.recentlyClosed.shift()
				})
				get().openTab(last.filePath)
			},

			reset: () => set(buildInitialState()),
		})),
		{ name: "workspaceStore" },
	),
)
