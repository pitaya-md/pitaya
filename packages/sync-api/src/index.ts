export type {
	DeviceEntry,
	RemoteVaultInfo,
	SubscriptionStatus,
	SubscriptionStatusKind,
} from "@pitaya/platform"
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
	mapDevice,
	mapDevices,
	mapRemoteVault,
	mapRemoteVaults,
	mapSubscriptionStatus,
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
