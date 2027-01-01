import type { DeviceInfo, RemoteVaultInfo, ServerCapabilities } from "@pitaya/platform"
import { type ApiClient, segment } from "./client"
import { expectOk } from "./errors"
import {
	type AcceptInviteResult,
	type DeviceEntry,
	type InvitePreview,
	mapAcceptedInvite,
	mapCapabilities,
	mapDevices,
	mapInvitePreview,
	mapRemoteVaults,
	mapSubscriptionStatus,
	optionalString,
	type SubscriptionStatus,
	toRecord,
} from "./mappers"

export interface SessionTokens {
	accessToken: string
	refreshToken: string
}

export interface AccountKeyFields {
	kdfVersion: number
	publicKey: string | null
	encryptedPrivateKey: string | null
}

export interface LoginResponse extends SessionTokens, AccountKeyFields {
	userId: string
	email: string
	displayName: string | null
}

export interface KdfParameters {
	algorithm: string
	memoryKib: number
	iterations: number
	parallelism: number
}

export interface PreloginResponse {
	kdfVersion: number
	kdfSalt: string | null
	kdf: KdfParameters
}

export interface RegisterKeyMaterial {
	kdfSalt: string
	publicKey: string
	encryptedPrivateKey: string
	recoveryWrappedPrivateKey: string | null
}

const DEFAULT_KDF: KdfParameters = {
	algorithm: "argon2id",
	memoryKib: 65536,
	iterations: 3,
	parallelism: 1,
}

function numberOr(value: unknown, fallback: number): number {
	return typeof value === "number" && Number.isFinite(value) ? value : fallback
}

export function mapAccountKeyFields(raw: Record<string, unknown>): AccountKeyFields {
	return {
		kdfVersion: numberOr(raw.kdf_version, 0),
		publicKey: optionalString(raw.public_key),
		encryptedPrivateKey: optionalString(raw.encrypted_private_key),
	}
}

export async function requestPrelogin(api: ApiClient, email: string): Promise<PreloginResponse> {
	const body = toRecord(
		await api.json<unknown>("POST", "/auth/v1/prelogin", "Prelogin", { json: { email } }),
	)
	const kdf = toRecord(body.kdf)
	return {
		kdfVersion: numberOr(body.kdf_version, 0),
		kdfSalt: optionalString(body.kdf_salt),
		kdf: {
			algorithm: optionalString(kdf.algorithm) ?? DEFAULT_KDF.algorithm,
			memoryKib: numberOr(kdf.memory_kib, DEFAULT_KDF.memoryKib),
			iterations: numberOr(kdf.iterations, DEFAULT_KDF.iterations),
			parallelism: numberOr(kdf.parallelism, DEFAULT_KDF.parallelism),
		},
	}
}

export interface RegisterResponse {
	userId: string
	email: string
	displayName: string
}

export interface RefreshedTokens {
	accessToken: string | null
	refreshToken: string | null
}

export interface CheckoutOptions {
	returnUrl: string
	completionUrl: string
}

export async function requestLogin(
	api: ApiClient,
	email: string,
	password: string,
	device: DeviceInfo,
): Promise<LoginResponse> {
	const raw = toRecord(
		await api.json<unknown>("POST", "/auth/v1/login", "Login", {
			json: {
				email,
				password,
				device_id: device.deviceId,
				device_name: device.deviceName,
				device_type: device.deviceType,
			},
		}),
	)
	const body = { ...toRecord(raw.user), ...raw }
	return {
		accessToken: String(body.access_token ?? ""),
		refreshToken: String(body.refresh_token ?? ""),
		userId: String(body.user_id ?? ""),
		email: String(body.email ?? email),
		displayName: optionalString(body.display_name),
		...mapAccountKeyFields(body),
	}
}

export async function requestRegister(
	api: ApiClient,
	email: string,
	password: string,
	displayName: string,
	keys?: RegisterKeyMaterial,
): Promise<RegisterResponse> {
	const body = toRecord(
		await api.json<unknown>("POST", "/auth/v1/register", "Register", {
			json: {
				email,
				password,
				display_name: displayName,
				...(keys
					? {
							kdf_salt: keys.kdfSalt,
							public_key: keys.publicKey,
							encrypted_private_key: keys.encryptedPrivateKey,
							recovery_wrapped_private_key: keys.recoveryWrappedPrivateKey ?? undefined,
						}
					: {}),
			},
		}),
	)
	return {
		userId: String(body.user_id ?? ""),
		email: String(body.email ?? email),
		displayName: optionalString(body.display_name) ?? displayName,
	}
}

export async function requestRefresh(
	api: ApiClient,
	refreshToken: string,
): Promise<RefreshedTokens> {
	const body = toRecord(
		await api.json<unknown>("POST", "/auth/v1/token/refresh", "Token refresh", {
			json: { refresh_token: refreshToken },
		}),
	)
	return {
		accessToken: optionalString(body.access_token),
		refreshToken: optionalString(body.refresh_token),
	}
}

export async function requestLogout(api: ApiClient, allDevices: boolean): Promise<void> {
	await api.send("POST", "/auth/v1/logout", "Logout", { json: { all_devices: allDevices } })
}

export async function getServerCapabilities(api: ApiClient): Promise<ServerCapabilities> {
	return mapCapabilities(await api.json<unknown>("GET", "/meta/v1/capabilities", "Capabilities"))
}

export async function listRemoteVaults(api: ApiClient): Promise<RemoteVaultInfo[]> {
	return mapRemoteVaults(await api.json<unknown>("GET", "/vaults/v1/", "List vaults"))
}

export interface AcceptedInviteLink {
	vault: AcceptInviteResult
	encryptedVaultKey: string | null
}

export async function acceptInviteToken(
	api: ApiClient,
	token: string,
): Promise<AcceptedInviteLink> {
	const raw = await api.json<unknown>("POST", "/vaults/v1/invites/accept", "Accept invite", {
		json: { token },
	})
	return {
		vault: mapAcceptedInvite(raw),
		encryptedVaultKey: optionalString(toRecord(raw).encrypted_vault_key),
	}
}

export async function previewInvite(api: ApiClient, token: string): Promise<InvitePreview> {
	return mapInvitePreview(
		await api.json<unknown>("GET", `/invites/v1/${segment(token)}`, "Invite preview"),
	)
}

export async function listDevices(api: ApiClient): Promise<DeviceEntry[]> {
	return mapDevices(await api.json<unknown>("GET", "/devices/v1/", "List devices"))
}

export async function revokeDevice(api: ApiClient, deviceId: string): Promise<void> {
	await api.send("DELETE", `/devices/v1/${segment(deviceId)}`, "Revoke device")
}

export async function getSubscriptionStatus(api: ApiClient): Promise<SubscriptionStatus> {
	const response = await api.request("GET", "/subscription/v1/status")
	if (response.status === 404) {
		return {
			status: "disabled",
			entitled: true,
			currentPeriodStart: null,
			currentPeriodEnd: null,
			entitlementExpiresAt: null,
			billingCycle: null,
			planProductId: null,
		}
	}
	await expectOk(response, "Subscription status")
	return mapSubscriptionStatus(await response.json())
}

function toHttpUrl(value: unknown): string | null {
	if (typeof value !== "string") return null
	try {
		const url = new URL(value)
		return url.protocol === "http:" || url.protocol === "https:" ? url.toString() : null
	} catch {
		return null
	}
}

export async function createCheckout(api: ApiClient, options: CheckoutOptions): Promise<string> {
	const body = toRecord(
		await api.json<unknown>("POST", "/subscription/v1/checkout", "Create checkout", {
			json: { return_url: options.returnUrl, completion_url: options.completionUrl },
		}),
	)
	const checkoutUrl = toHttpUrl(body.checkout_url)
	if (!checkoutUrl) throw new Error("Pitaya Sync did not return a checkout URL.")
	return checkoutUrl
}
