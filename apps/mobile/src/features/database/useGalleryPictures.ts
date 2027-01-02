import { useEffect, useState } from "react"

import { type DatabasePage, readGalleryPictures } from "@/platform/databases"
import { useVaultStore } from "@/stores/vaultStore"

const NO_PICTURES: ReadonlyMap<string, string> = new Map()

/** The address of the picture of each card. Those of the last page stay until the next ones came. */
export function useGalleryPictures(page: DatabasePage): ReadonlyMap<string, string> {
	const vaultPath = useVaultStore((state) => state.vault?.path ?? null)
	const [pictures, setPictures] = useState(NO_PICTURES)

	useEffect(() => {
		if (!vaultPath) return
		let isOld = false
		readGalleryPictures(vaultPath, page).then(
			(next) => {
				if (!isOld) setPictures(next)
			},
			(error: unknown) => console.warn("[databases] the pictures were not read:", error),
		)
		return () => {
			isOld = true
		}
	}, [page, vaultPath])

	return pictures
}
