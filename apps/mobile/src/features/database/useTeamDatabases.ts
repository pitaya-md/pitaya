import { useTemplateSharingStore } from "@pitaya/core"
import { useMemo } from "react"

import { type DatabasePreset, readDatabasePreset } from "@/platform/databases"

/** A database that someone of the team shared. */
export interface TeamDatabase extends DatabasePreset {
	shareId: string
	groupName: string | null
	ownerName: string
}

export function useTeamDatabases(): TeamDatabase[] {
	const shared = useTemplateSharingStore((state) => state.teamDatabasePresets)
	return useMemo(
		() =>
			shared.flatMap(({ preset: text, ...team }) => {
				const preset = readDatabasePreset(text)
				return preset ? [{ ...preset, ...team, id: `team-${team.shareId}` }] : []
			}),
		[shared],
	)
}
