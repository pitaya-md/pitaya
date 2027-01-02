import * as WebBrowser from "expo-web-browser"
import { useSyncExternalStore } from "react"

import { getAccountServer, subscribeAccountServer } from "@/features/account/accountServer"
import { activeServerUrl } from "@/platform/activeServer"
import { askCore, CoreProblem, hasCore } from "@/platform/core"
import { forgetSession, onSessionEnded } from "@/platform/session"
import { useAuthStore } from "@/stores/authStore"
import { useSyncStore } from "@/stores/syncStore"

import type { Account } from "../../../modules/pitaya-core"

export type { Account }

export interface AccountState {
	/** False in Expo Go. */
	isAvailable: boolean
	isLoading: boolean
	account: Account | null
	/** The address of the server. */
	server: string
	/** The email of the account that someone removed this phone from. */
	removedFrom: string | null
	/** The email of the account that was deleted while this phone was signed in to it. */
	deletedAccount: string | null
	/** Such as a session that ended in the background. */
	problem: CoreProblem | null
}

const DELETED_ACCOUNT = "This account was deleted. Your notes stay on this phone."

/** Why this phone is signed out, when the person did not do it here. */
export function whySignedOut({ deletedAccount, removedFrom }: AccountState): string | null {
	if (deletedAccount) return DELETED_ACCOUNT
	return removedFrom ? `This device was removed from ${removedFrom}.` : null
}

const SIGN_IN_LINK = "pitaya://sign-in"

const listeners = new Set<() => void>()
let state: AccountState | null = null
let lastLoad = 0

function setState(next: Partial<AccountState>): void {
	state = { ...getAccountState(), ...next }
	for (const listener of listeners) listener()
}

export function getAccountState(): AccountState {
	state ??= {
		account: null,
		deletedAccount: null,
		isAvailable: hasCore,
		isLoading: hasCore,
		problem: null,
		removedFrom: null,
		server: getAccountServer(),
	}
	return state
}

export function subscribeAccount(listener: () => void): () => void {
	listeners.add(listener)
	return () => {
		listeners.delete(listener)
	}
}

export function useAccount(): AccountState {
	return useSyncExternalStore(subscribeAccount, getAccountState, getAccountState)
}

async function loadAccount(ended: CoreProblem | null = null): Promise<void> {
	if (!hasCore) return
	const load = ++lastLoad
	const server = getAccountServer()
	if (server !== getAccountState().server) setState({ account: null, isLoading: true, server })
	try {
		const [account, removedFrom, deletedAccount] = await askCore((core) =>
			Promise.all([core.account(server), core.removedFrom(server), core.deletedAccount(server)]),
		)
		if (load !== lastLoad) return
		const problem = deletedAccount ? null : ended
		setState({ account, deletedAccount, isLoading: false, problem, removedFrom })
	} catch (error) {
		if (load === lastLoad) setState({ isLoading: false, problem: error as CoreProblem })
	}
}

async function accountChanged(server: string, ended?: CoreProblem): Promise<void> {
	forgetSession(server)
	await Promise.all([
		loadAccount(ended),
		server === activeServerUrl() ? useAuthStore.getState().checkAuth(server) : null,
	])
}

/**
 * Opens the page of the server in the browser sheet of the system. `null` when the person closed it.
 */
export async function signIn(page: "signIn" | "register" = "signIn"): Promise<Account | null> {
	const server = getAccountServer()
	const url = await askCore((core) => core.beginSignIn(server, page === "register"))
	const result = await WebBrowser.openAuthSessionAsync(url, SIGN_IN_LINK)
	if (result.type !== "success") return null
	const account = await askCore((core) => core.finishSignIn(server, result.url))
	await accountChanged(server)
	return account
}

/** Signs out on this phone even when the server cannot be told, and then fails. */
export async function signOut({ everywhere = false } = {}): Promise<void> {
	const server = getAccountServer()
	if (server === activeServerUrl()) await useSyncStore.getState().stopSync()
	try {
		await askCore((core) => core.signOut(server, everywhere))
	} finally {
		await accountChanged(server)
	}
}

/** Profile, email, password, recovery key and devices are changed there. */
export async function openAccountPage(): Promise<void> {
	const server = getAccountServer()
	const page = await askCore((core) => core.accountPage(server))
	await WebBrowser.openBrowserAsync(page)
	await loadAccount()
}

/** Takes the password or the recovery key. Returns a recovery key when the account got its keys now. */
export async function unlockKeys(typed: string): Promise<{ recoveryKey: string | null }> {
	const server = getAccountServer()
	const recoveryKey = await askCore((core) => core.unlockKeys(server, typed))
	await loadAccount()
	void useSyncStore
		.getState()
		.syncNow()
		.catch((error: unknown) => console.warn("[Vault could not be opened]", error))
	return { recoveryKey }
}

export function startAccount(): () => void {
	void loadAccount()
	const unsubscribes = [
		subscribeAccountServer(() => void loadAccount()),
		onSessionEnded((server) => {
			const ended = new CoreProblem("signedOut", "Your session has ended. Sign in again.")
			if (server === getAccountServer() && getAccountState().account) {
				void accountChanged(server, ended)
			} else if (server === activeServerUrl() && useAuthStore.getState().authenticated) {
				void useAuthStore.getState().checkAuth(server)
			}
		}),
	]
	return () => {
		for (const unsubscribe of unsubscribes) unsubscribe()
	}
}
