import { requireOptionalNativeModule } from "expo"

export interface NoteSummary {
	path: string
	title: string
	/** Empty at the top of the vault. */
	folder: string
	/** Milliseconds since 1970. */
	modified: number
	/** The first line with text, without marks of Markdown. Empty when the note has none. */
	firstLine: string
}

export interface Account {
	userId: string
	email: string
	displayName: string | null
	/** Without them a private vault stays closed until the person enters the password. */
	hasKeys: boolean
}

/** Who can read the content of a vault: the server too, or only its members. */
export type Protection = "standard" | "private"

/**
 * `locked` needs `unlockKeys` first, `waiting` needs another member to share the key, and `lost`
 * means that nobody can open the content any more.
 */
export type VaultAccess = "open" | "locked" | "waiting" | "lost"

export interface ServerVault {
	id: string
	name: string
	role: "owner" | "admin" | "editor" | "viewer" | "guest" | "unknown"
	protection: Protection
	access: VaultAccess
	teamId: string | null
	memberCount: number | null
	noteCount: number | null
}

/** The `code` of the errors of the core. */
export type Problem =
	| "badAddress"
	| "offline"
	| "busy"
	| "signedOut"
	| "signInExpired"
	| "wrongPassword"
	| "wrongRecoveryKey"
	| "keysLocked"
	| "noAccess"
	| "planLimit"
	| "tooManyVaults"
	| "tooManyDevices"
	| "serverTooOld"
	| "notFound"
	| "vault"
	| "other"

/** What someone can do in a vault that they are invited to. */
export type InviteRole = "admin" | "editor" | "viewer" | "guest"

/** What the manifest of a community theme says. */
export interface ThemeManifest {
	id: string
	/** What the settings call the theme. */
	name: string
	displayName: string
	version: string
	/** The paths of both stylesheets, inside of the folder of the theme. */
	light: string
	dark: string
}

/** Every `server` is an address, and each keeps its own account. */
export interface PitayaCoreModule {
	/** The notes that changed last, the newest first. `vault` is a path on the disk, not a URI. */
	recentNotes(vault: string, limit: number): Promise<NoteSummary[]>

	/** Whether this app can use what answers there. Returns the address as it is stored. */
	checkServer(server: string): Promise<string>
	account(server: string): Promise<Account | null>
	/** The email of the account that someone removed this phone from, until the next sign-in. */
	removedFrom(server: string): Promise<string | null>
	/** Returns the page to open in the browser of the system. It goes into no log. */
	beginSignIn(server: string, registers: boolean): Promise<string>
	/** Takes the `pitaya://sign-in` link that the page came back with. */
	finishSignIn(server: string, link: string): Promise<Account>
	signOut(server: string, everywhere: boolean): Promise<void>
	/** The page where the person changes the account. It opens the account, so it goes into no log. */
	accountPage(server: string): Promise<string>
	/** Takes the password or the recovery key. Returns a recovery key if the account had no keys. */
	unlockKeys(server: string, typed: string): Promise<string | null>

	vaults(server: string): Promise<ServerVault[]>
	/** Use the same `id`, a UUID, again after a lost answer, so that no second vault appears. */
	createVault(
		server: string,
		id: string,
		name: string,
		protection: Protection,
	): Promise<ServerVault>
	deleteVault(server: string, id: string): Promise<void>
	vaultAccess(server: string, id: string): Promise<VaultAccess>
	/**
	 * Use the same `id`, a UUID, again after a lost answer. `note` is the one that a guest may edit.
	 * Returns the link to send, which opens the vault, so it goes into no log. `null` when the server
	 * sends the invitation itself.
	 */
	invite(
		server: string,
		vault: string,
		id: string,
		email: string,
		role: InviteRole,
		note: string | null,
	): Promise<string | null>
	/** `key` is what the link has after `k=`. */
	acceptInvite(server: string, token: string, key: string | null): Promise<ServerVault>

	/** For what TypeScript still asks the server itself. */
	deviceId(server: string): Promise<string>
	/** Pass the token that the server refused to get another one. */
	accessToken(server: string, refused: string | null): Promise<string>
	vaultKey(server: string, id: string): Promise<string | null>

	/** Rejects with the reason when the manifest is not valid. */
	readThemeManifest(source: string): Promise<ThemeManifest>
	/**
	 * The built-in theme in light and dark, as JSON in the shape of `src/theme/builtinThemes.json`.
	 * `appearance` is JSON too: that part of `app.json`, with what the person changed.
	 */
	builtinThemes(appearance: string): Promise<string>
	/** Takes the texts of the manifest and of both stylesheets. Answers like `builtinThemes`. */
	communityThemes(
		appearance: string,
		manifest: string,
		light: string,
		dark: string,
	): Promise<string>
}

/** The core in Rust. Expo Go does not have it. */
export const PitayaCore = requireOptionalNativeModule<PitayaCoreModule>("PitayaCore")
