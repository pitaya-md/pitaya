import type { Platform } from "@pitaya/platform"

import { PitayaNative } from "../../modules/pitaya-native"
import { resolveActualFileUri } from "./fileUri"
import { unsupportedPhase1 } from "./unsupported"

export const documentImportApi = {
	extractPdfText: async ({ path }) => {
		if (!PitayaNative) return unsupportedPhase1("documentImport.extractPdfText")
		const pages = await PitayaNative.extractPdfText(await resolveActualFileUri(path))
		return { pages: pages.map((text, index) => ({ pageNumber: index + 1, text })) }
	},
} satisfies Platform["documentImport"]
