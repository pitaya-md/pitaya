let currentVaultPath: string | null = null

export function setVaultRuntimeState(vaultPath: string | null): void {
	currentVaultPath = vaultPath
}

export function getCurrentVaultPath(): string | null {
	return currentVaultPath
}
