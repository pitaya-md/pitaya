import { getPlatform } from "@pitaya/platform"
import { beforeEach, describe, expect, it, vi } from "vitest"
import { useAuthStore } from "../../stores/authStore"
import {
	createDefaultSyncConfig,
	DEFAULT_SYNC_SERVER_URL,
	normalizeSyncConfig,
	useRemoteVaultStore,
} from "../../stores/remoteVaultStore"
import { useSubscriptionStore } from "../../stores/subscriptionStore"
import { DEFAULT_SELF_HOSTED_SYNC_SERVER_URL } from "../../sync/serverConfig"

const { updateSyncConfig } = vi.hoisted(() => ({ updateSyncConfig: vi.fn() }))

vi.mock("../../sync/syncConfig", async (importOriginal) => ({
	...(await importOriginal<typeof import("../../sync/syncConfig")>()),
	updateSyncConfig,
}))
const getUser = vi.fn()
const getSubscriptionStatus = vi.fn()

beforeEach(() => {
	vi.clearAllMocks()
	updateSyncConfig.mockResolvedValue(undefined)
	useAuthStore.setState({
		authenticated: false,
		user: null,
		serverUrl: DEFAULT_SYNC_SERVER_URL,
	})
	useRemoteVaultStore.setState({
		linkedVaultId: null,
		syncConfig: createDefaultSyncConfig(),
	})
	useSubscriptionStore.setState({
		statusByServer: {},
		loading: false,
		error: null,
		block: null,
	})
	vi.mocked(getPlatform).mockReturnValue({
		account: {
			getUser,
		},
		subscription: {
			getStatus: getSubscriptionStatus,
		},
	} as never)
	getSubscriptionStatus.mockResolvedValue({
		status: "active",
		entitled: true,
		currentPeriodStart: null,
		currentPeriodEnd: null,
		entitlementExpiresAt: null,
		billingCycle: null,
		planProductId: null,
	})
})

describe("remoteVaultStore sync config", () => {
	it("normalizes legacy sync config with vault-scoped defaults", () => {
		expect(
			normalizeSyncConfig({
				remoteVaultId: "remote-vault-id",
				selfHosted: true,
			}),
		).toEqual({
			...createDefaultSyncConfig(),
			remoteVaultId: "remote-vault-id",
			selfHosted: true,
			serverUrl: DEFAULT_SELF_HOSTED_SYNC_SERVER_URL,
			selfHostedEnvironment: {},
		})
	})

	it("rejects enabling sync without an authenticated account", async () => {
		getUser.mockResolvedValue(null)

		await expect(useRemoteVaultStore.getState().setSyncEnabled("/vault", true)).rejects.toThrow(
			"Sign in before enabling sync",
		)

		expect(updateSyncConfig).not.toHaveBeenCalled()
		expect(useRemoteVaultStore.getState().syncConfig.enabled).toBe(false)
	})

	it("persists enabling sync after authentication is confirmed", async () => {
		getUser.mockResolvedValue({
			userId: "user-id",
			email: "jane@example.com",
			displayName: "Jane Doe",
		})

		await useRemoteVaultStore.getState().setSyncEnabled("/vault", true)

		expect(updateSyncConfig).toHaveBeenCalledWith("/vault", { enabled: true })
		expect(useRemoteVaultStore.getState().syncConfig.enabled).toBe(true)
	})

	it("blocks enabling Pitaya Cloud sync without an active plan", async () => {
		getUser.mockResolvedValue({
			userId: "user-id",
			email: "jane@example.com",
			displayName: "Jane Doe",
		})
		getSubscriptionStatus.mockResolvedValue({
			status: "none",
			entitled: false,
			currentPeriodStart: null,
			currentPeriodEnd: null,
			entitlementExpiresAt: null,
			billingCycle: null,
			planProductId: null,
		})

		await expect(useRemoteVaultStore.getState().setSyncEnabled("/vault", true)).rejects.toThrow(
			"A Pitaya Cloud plan is required",
		)

		expect(updateSyncConfig).not.toHaveBeenCalled()
		expect(useRemoteVaultStore.getState().syncConfig.enabled).toBe(false)
		expect(useSubscriptionStore.getState().block?.code).toBe("subscription_required")
	})
})
