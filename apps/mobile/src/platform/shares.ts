import { createNoteSharesService, createTemplateSharesService } from "@pitaya/sync-api"

import { activeServerUrl } from "./activeServer"
import { serverClient } from "./serverApi"
import { loadVaultKey } from "./session"
import { shareCrypto } from "./shareCrypto"

const deps = {
	client: () => serverClient(),
	crypto: shareCrypto,
	loadVaultKey: (vaultId: string) => loadVaultKey(activeServerUrl(), vaultId),
}

export const sharesApi = createNoteSharesService(deps)

export const templateSharesApi = createTemplateSharesService(deps)
