export type { RemoteVaultInfo } from "@pitaya/platform"
export {
	ApiClient,
	type ApiClientOptions,
	type FetchLike,
	normalizeServerUrl,
	type RequestOptions,
	type TokenProvider,
} from "./client"
export { type CollabTicket, collabSocketUrl, createCollabTicket } from "./collab"
export * from "./endpoints"
export { expectOk, isRetriable, SyncError, type SyncErrorKind, subscriptionCode } from "./errors"
export {
	absoluteUrl,
	type DeviceEntry,
	mapDevice,
	mapDevices,
	mapRemoteVault,
	mapRemoteVaults,
	mapSubscriptionStatus,
	type SubscriptionStatus,
	type SubscriptionStatusKind,
} from "./mappers"
