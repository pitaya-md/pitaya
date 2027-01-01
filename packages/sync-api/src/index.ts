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
export {
	expectOk,
	isCursorExpired,
	isPayloadTooLarge,
	isRetriable,
	SyncError,
	type SyncErrorKind,
	subscriptionAccessMessage,
	subscriptionCode,
	throttleDelayMs,
} from "./errors"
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
export {
	createNoteSharesService,
	type ShareCrypto,
	type ShareKeyMaterial,
	type ShareServiceDeps,
} from "./noteSharesService"
export * from "./shares"
export { createTemplateSharesService } from "./templateSharesService"
export * from "./templates"
