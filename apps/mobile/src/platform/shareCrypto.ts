import type { ShareCrypto } from "@pitaya/sync-api"
import {
	createShareKey,
	decodeShareKey,
	decodeVek,
	encodeShareKey,
	openShareBundle,
	sealShareBundle,
	unwrapShareKey,
} from "@pitaya/sync-engine"

export const shareCrypto: ShareCrypto = {
	decodeVek,
	createShareKey,
	unwrapShareKey,
	encodeShareKey,
	decodeShareKey,
	sealShareBundle,
	openShareBundle,
}
