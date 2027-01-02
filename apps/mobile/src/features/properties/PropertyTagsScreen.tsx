import { useState } from "react"

import { FormRow, FormSection } from "@/components/ui/Form"
import type { SymbolName } from "@/components/ui/Symbol"
import { useRouteProperty } from "@/features/properties/PropertiesContext"
import { PropertyTextField } from "@/features/properties/PropertyControls"
import { PropertyScreen } from "@/features/properties/PropertyScreen"
import { PropertyFooterSection } from "@/features/properties/PropertyValueScreens"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import { useNoteIndexStore } from "@/notes/noteIndex"
import type { NoteProperty } from "@/platform/properties"
import { selectUsedTags, useTagsStore } from "@/stores/tagsStore"

const SELECTED_ICON: SymbolName = { name: "circle-check", sf: "checkmark.circle.fill" }
const UNSELECTED_ICON: SymbolName = { name: "circle", sf: "circle" }
const TAG_LIMIT = 50

interface TagChoice {
	count: number
	selected: boolean
	tag: string
}

function normalizeTag(value: string): string {
	return value.trim().replace(/^#+/, "").trim().toLocaleLowerCase()
}

function TagsForm({
	properties,
	property,
}: {
	properties: NoteProperties
	property: NoteProperty
}) {
	const indexed = useNoteIndexStore((state) => state.vaultPath !== null)
	const usedTags = useTagsStore(selectUsedTags)
	const persisted = property.values.map(({ id }) => id)
	const persistedKey = persisted.join("\u0000")
	const [optimistic, setOptimistic] = useState<{ source: string; tags: string[] } | null>(null)
	const [query, setQuery] = useState("")
	const [fieldVersion, setFieldVersion] = useState(0)
	const tags = optimistic?.source === persistedKey ? optimistic.tags : persisted
	const selectedKeys = new Set(tags.map((tag) => tag.toLocaleLowerCase()))
	const normalized = normalizeTag(query)

	const choices: TagChoice[] = [
		...tags.map((tag) => ({
			count: usedTags.find((used) => used.tag === tag.toLowerCase())?.notes ?? 0,
			selected: true,
			tag,
		})),
		...usedTags
			.filter((entry) => !selectedKeys.has(entry.tag.toLocaleLowerCase()))
			.map((entry) => ({ count: entry.notes, selected: false, tag: entry.tag })),
	]
	const filtered = (
		normalized
			? choices.filter((choice) => choice.tag.toLocaleLowerCase().includes(normalized))
			: choices
	).slice(0, TAG_LIMIT)
	const canCreate =
		Boolean(normalized) &&
		!selectedKeys.has(normalized) &&
		!choices.some((choice) => choice.tag.toLocaleLowerCase() === normalized)

	function choose(tag: string, next: string[]) {
		setOptimistic({ source: persistedKey, tags: next })
		void properties.edit(property, { choose: tag }).then((saved) => {
			if (!saved) setOptimistic(null)
		})
	}

	function toggle(choice: TagChoice) {
		const key = choice.tag.toLocaleLowerCase()
		choose(
			choice.tag,
			choice.selected
				? tags.filter((tag) => tag.toLocaleLowerCase() !== key)
				: [...tags, choice.tag],
		)
	}

	function create() {
		if (!canCreate) return
		choose(normalized, [...tags, normalized])
		setQuery("")
		setFieldVersion((version) => version + 1)
	}

	return (
		<>
			<FormSection>
				<PropertyTextField
					key={fieldVersion}
					keyboard="tag"
					onChangeText={setQuery}
					onSubmit={create}
					placeholder="Search or create a tag"
				/>
			</FormSection>
			<FormSection>
				{canCreate ? (
					<FormRow
						icon={{ name: "plus", sf: "plus" }}
						onPress={create}
						tint
						title={`Create #${normalized}`}
					/>
				) : null}
				{filtered.map((choice) => (
					<FormRow
						icon={choice.selected ? SELECTED_ICON : UNSELECTED_ICON}
						key={choice.tag}
						onPress={() => toggle(choice)}
						title={`#${choice.tag}`}
						value={choice.count > 0 ? String(choice.count) : undefined}
					/>
				))}
				{!indexed && filtered.length === 0 ? <FormRow disabled title="Loading tags…" /> : null}
				{indexed && filtered.length === 0 && !canCreate ? (
					<FormRow disabled title="No tags yet" />
				) : null}
			</FormSection>
			<PropertyFooterSection properties={properties} property={property} />
		</>
	)
}

export function PropertyTagsScreen() {
	const { properties, property } = useRouteProperty()
	return (
		<PropertyScreen title={property?.name ?? "Tags"}>
			{property ? (
				<TagsForm key={property.key} properties={properties} property={property} />
			) : null}
		</PropertyScreen>
	)
}
