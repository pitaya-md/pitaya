export class SyncError extends Error {
	constructor(
		message: string,
		readonly status: number,
	) {
		super(message)
		this.name = "SyncError"
	}
}

export async function expectOk(response: Response, label: string): Promise<Response> {
	if (response.ok) return response
	const body = await response.text().catch(() => "")
	throw new SyncError(`${label} failed: HTTP ${response.status}: ${body}`, response.status)
}
