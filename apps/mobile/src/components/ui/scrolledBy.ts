import { createContext, type RefObject } from "react"

/**
 * How far a view of ours scrolled, for what the app shows inside of it. React Native only knows how far
 * its own lists scrolled, so it measures the places there without it.
 */
export const ScrolledBy = createContext<RefObject<number> | null>(null)

/**
 * For what somebody presses in such a view: the same wrong place would end the press as soon as the
 * finger moves a little. A finger that scrolls still ends it.
 */
export const SCROLLED_PRESS = { bottom: 10_000, left: 20, right: 20, top: 10_000 }
