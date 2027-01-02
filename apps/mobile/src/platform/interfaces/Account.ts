export interface CurrentUser {
	userId: string
	email: string
	displayName: string | null
}

export interface Account {
	/** Who is signed in on this server. */
	getUser(serverUrl: string): Promise<CurrentUser | null>
}
