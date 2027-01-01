/**
 * What the desktop asks and the phone core does not do yet. Each answer is `unsupported`, so a
 * screen cannot treat it as done.
 */

export interface Unsupported {
	status: "unsupported"
}

const UNSUPPORTED: Unsupported = { status: "unsupported" }

/**
 * NOT WIRED: the phone core cannot write `files.exclude_patterns`. The desktop turns a hidden item
 * into a pattern in `crates/onboarding/src/folder.rs` (`Item::pattern`) and saves it in
 * `AfterOpening`. Until that exists, every item of the folder shows.
 */
export function saveFolderExclusions(_patterns: readonly string[]): Unsupported {
	return UNSUPPORTED
}

/**
 * NOT WIRED: the phone core does not list the invitations that wait for this account.
 * The desktop reads them in `crates/sync_ui/src/start` (`AccountStart`, the vault list).
 */
export function listPendingInvites(): Unsupported {
	return UNSUPPORTED
}

/**
 * NOT WIRED: the phone core does not say whether the email of the account is confirmed.
 * The desktop shows that notice on the vault list of `crates/sync_ui/src/start`.
 */
export function unconfirmedEmail(): Unsupported {
	return UNSUPPORTED
}
