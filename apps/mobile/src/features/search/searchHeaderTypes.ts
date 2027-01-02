import type { SearchFilter } from "@/features/search/searchQuery"
import type { VaultTag } from "@/platform"
import type { FolderNoteCount } from "@/vault/folders"

/** Asks the field for something that typing did not do. A new `id` is a new request. */
export interface SearchFieldRequest {
	focus: boolean
	id: number
	text: string
}

export interface SearchHeaderProps {
	filters: readonly SearchFilter[]
	folders: readonly FolderNoteCount[]
	onChangeText: (text: string) => void
	onClear: () => void
	onClearFilters: () => void
	onSelectFolder: (path: string | null) => void
	onSubmit: () => void
	onToggleTag: (tag: string) => void
	request: SearchFieldRequest | null
	tags: readonly VaultTag[]
	text: string
}

export const SEARCH_PLACEHOLDER = "Notes, text, tags, and actions"
