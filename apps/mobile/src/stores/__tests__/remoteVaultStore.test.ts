import { beforeEach, describe, expect, it, vi } from "vitest"

import { getPlatform } from "@/platform"
import { useAuthStore } from "@/stores/authStore"
import { useRemoteVaultStore } from "@/stores/remoteVaultStore"
import { DEFAULT_SELF_HOSTED_SYNC_SERVER_URL, DEFAULT_SYNC_SERVER_URL } from "@/sync/serverConfig"
import { createDefaultSyncConfig, normalizeSyncConfig } from "@/sync/syncConfig"

vi.mock("@/platform", () => import("@/stores/__tests__/mockPlatform"))

const { updateSyncConfig } = vi.hoisted(() => ({ updateSyncConfig: vi.fn() }))

vi.mock("../../sync/syncConfig", async (importOriginal) => ({
	...(await importOriginal<typeof import("@/sync/syncConfig")>()),
	updateSyncConfig,
}))
const getUser = vi.fn()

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
	vi.mocked(getPlatform).mockReturnValue({
		account: {
			getUser,
		},
	} as never)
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
})
