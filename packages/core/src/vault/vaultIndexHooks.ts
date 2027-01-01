import type { FileEntry } from "@pitaya/platform"
import { getVaultIndex, useVaultStore } from "../stores/vaultStore"

export function useFolderEntries(folderPath: string): readonly FileEntry[] {
	return useVaultStore(() => getVaultIndex().getChildEntries(folderPath))
}

export function useVaultModifiedTimes(): ReadonlyMap<string, number> {
	return useVaultStore(() => getVaultIndex().getModifiedTimes())
}
