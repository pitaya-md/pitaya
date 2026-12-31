import {
	getFolderNoteCounts,
	selectSortedTags,
	useTagsStore,
	useVaultStore,
} from "@pitaya/core"
import { getActiveSearchWord, useSearchStore } from "@pitaya/search"
import { useLocalSearchParams } from "expo-router"
import { useEffect, useMemo, useState } from "react"

import { ActionResults } from "@/features/search/ActionResults"
import { FilterValues } from "@/features/search/FilterValues"
import { SearchHeader } from "@/features/search/SearchHeader"
import { SearchResults } from "@/features/search/SearchResults"
import { SearchStart } from "@/features/search/SearchStart"
import type { SearchFieldRequest } from "@/features/search/searchHeaderTypes"
import {
	buildRawQuery,
	extractCompleteFilters,
	formatFilter,
	getSearchMode,
	type SearchFilter,
	type SearchQueryState,
} from "@/features/search/searchQuery"
import { useEnsureVaultIndexed } from "@/features/search/vaultIndexing"

const SEARCH_DEBOUNCE_MS = 150
const EMPTY_QUERY: SearchQueryState = { filters: [], text: "" }

export function SearchScreen() {
	const params = useLocalSearchParams<{ request?: string; tag?: string; text?: string }>()
	const vault = useVaultStore((state) => state.vault)
	const files = useVaultStore((state) => state.files)
	const tagIndex = useTagsStore((state) => state.tagIndex)
	const tagColors = useTagsStore((state) => state.tagColors)
	const [query, setQuery] = useState<SearchQueryState>(EMPTY_QUERY)
	const [openedRequest, setOpenedRequest] = useState<string | undefined>(undefined)
	const [fieldRequest, setFieldRequest] = useState<SearchFieldRequest | null>(null)
	useEnsureVaultIndexed()

	const setFieldText = (text: string, focus = false) => {
		setFieldRequest((current) => ({ focus, id: (current?.id ?? 0) + 1, text }))
	}

	if (params.request !== openedRequest) {
		setOpenedRequest(params.request)
		const text = params.text ?? ""
		setQuery({ filters: params.tag ? [{ key: "tag", value: params.tag }] : [], text })
		setFieldText(text, !params.tag)
	}

	const raw = buildRawQuery(query)
	const mode = getSearchMode(query)
	const vaultName = vault?.name ?? "Vault"

	useEffect(() => {
		if (mode.kind !== "results") return
		const timer = setTimeout(() => {
			void useSearchStore.getState().runQuery(raw)
		}, SEARCH_DEBOUNCE_MS)
		return () => clearTimeout(timer)
	}, [mode.kind, raw])

	const folders = useMemo(
		() => (vault ? getFolderNoteCounts(files, vault.path) : []),
		[files, vault],
	)
	const tags = useMemo(() => selectSortedTags({ tagIndex, tagColors }), [tagColors, tagIndex])

	const applyQuery = (next: SearchQueryState) => {
		const extracted = extractCompleteFilters(next.filters, next.text)
		setQuery(extracted)
		setFieldText(extracted.text)
	}

	const changeText = (text: string) => {
		const extracted = extractCompleteFilters(query.filters, text)
		setQuery(extracted)
		if (extracted.text !== text) setFieldText(extracted.text)
	}

	const setFilters = (filters: SearchFilter[]) => setQuery((current) => ({ ...current, filters }))

	const removeFilter = (filter: SearchFilter) =>
		setFilters(query.filters.filter((other) => formatFilter(other) !== formatFilter(filter)))

	const selectFolder = (path: string | null) => {
		const others = query.filters.filter((filter) => filter.key !== "path")
		setFilters(path ? [...others, { key: "path", value: path }] : others)
	}

	const toggleTag = (tag: string) => {
		const filter: SearchFilter = { key: "tag", value: tag }
		if (query.filters.some((other) => formatFilter(other) === formatFilter(filter))) {
			removeFilter(filter)
		} else {
			setFilters([...query.filters, filter])
		}
	}

	const completeFilter = (filter: SearchFilter) => {
		const start = query.text.length - getActiveSearchWord(query.text).length
		applyQuery({
			filters: query.filters,
			text: `${query.text.slice(0, start)}${formatFilter(filter)} `,
		})
	}

	const submit = () => {
		if (mode.kind !== "results") return
		useSearchStore.getState().addRecentQuery(raw)
		void useSearchStore.getState().runQuery(raw)
	}

	return (
		<>
			<SearchHeader
				filters={query.filters}
				folders={folders}
				onChangeText={changeText}
				onClear={() => applyQuery(EMPTY_QUERY)}
				onClearFilters={() => setFilters([])}
				onSelectFolder={selectFolder}
				onSubmit={submit}
				onToggleTag={toggleTag}
				request={fieldRequest}
				tags={tags}
				text={query.text}
			/>
			{mode.kind === "start" ? (
				<SearchStart onApplyQuery={applyQuery} tags={tags} vaultName={vaultName} />
			) : null}
			{mode.kind === "actions" ? <ActionResults query={mode.query} /> : null}
			{mode.kind === "values" ? (
				<FilterValues folders={folders} mode={mode} onChoose={completeFilter} tags={tags} />
			) : null}
			{mode.kind === "results" ? (
				<SearchResults
					filters={query.filters}
					onRemoveFilter={removeFilter}
					raw={raw}
					tags={tags}
					text={query.text}
					vaultName={vaultName}
				/>
			) : null}
		</>
	)
}
