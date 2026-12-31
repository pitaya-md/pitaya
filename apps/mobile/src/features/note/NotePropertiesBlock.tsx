import { getPlatform } from "@pitaya/platform"
import {
	getPropertyValueHref,
	getPropertyValueList,
	isEmptyPropertyValue,
	type PropertyDefinition,
	resolvePropertyOption,
} from "@pitaya/properties"
import { useEffect, useEffectEvent, useRef, useState, useSyncExternalStore } from "react"
import {
	Platform,
	Pressable,
	StyleSheet,
	Text,
	TextInput,
	type TextInputProps,
	View,
} from "react-native"

import { SymbolIcon } from "@/components/ui/Symbol"
import { ValueMenu } from "@/components/ui/ValueMenu"
import { OptionPill } from "@/features/database/DatabaseCells"
import { toast } from "@/features/feedback/useToast"
import { buildValueMenu, propertyEditor } from "@/features/properties/propertyMenus"
import {
	formatPropertyValue,
	getBaseType,
	getPropertyTags,
	getTypeIcon,
	routeForDefinition,
} from "@/features/properties/propertyPresentation"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import { commitPropertyText, propertyDraft } from "@/features/properties/propertyText"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import { useMobileColors } from "@/hooks/useMobileColors"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"
/** The decimal pad of the iPhone has no minus sign. */
const NUMBER_KEYBOARD = IS_IOS ? "numbers-and-punctuation" : "decimal-pad"
const PREVIEW_ROWS = 4
const MAX_PILLS = 3

function textInputProps(baseType: string): TextInputProps {
	const exact: TextInputProps = { autoCapitalize: "none", autoCorrect: false }
	switch (baseType) {
		case "number":
			return { ...exact, keyboardType: NUMBER_KEYBOARD }
		case "email":
			return { ...exact, keyboardType: "email-address" }
		case "url":
			return { ...exact, keyboardType: "url" }
		case "phone":
			return { ...exact, keyboardType: "phone-pad" }
		default:
			return {}
	}
}

let collapsed = false
const collapseListeners = new Set<() => void>()

function subscribeCollapsed(listener: () => void): () => void {
	collapseListeners.add(listener)
	return () => {
		collapseListeners.delete(listener)
	}
}

function getCollapsed(): boolean {
	return collapsed
}

function toggleCollapsed(): void {
	collapsed = !collapsed
	for (const listener of collapseListeners) listener()
}

function Pills({ definition, value }: { definition: PropertyDefinition; value: unknown }) {
	const { colors } = useMobileColors()
	const tags = getBaseType(definition) === "tags"
	const items = tags ? getPropertyTags(value) : getPropertyValueList(value).map(String)
	const shown = items.slice(0, MAX_PILLS)
	return (
		<View style={styles.pills}>
			{shown.map((item) =>
				tags ? (
					<View key={item} style={[styles.tag, { backgroundColor: colors.tagBackground }]}>
						<Text numberOfLines={1} style={[styles.tagText, { color: colors.tagText }]}>
							#{item}
						</Text>
					</View>
				) : (
					<OptionPill key={item} option={resolvePropertyOption(definition, item)} />
				),
			)}
			{items.length > shown.length ? (
				<Text style={[styles.more, { color: colors.secondaryLabel }]}>
					+{items.length - shown.length}
				</Text>
			) : null}
		</View>
	)
}

function PropertyValue({ definition, value }: { definition: PropertyDefinition; value: unknown }) {
	const { colors } = useMobileColors()
	const baseType = getBaseType(definition)
	if (baseType === "checkbox") {
		return (
			<SymbolIcon
				color={value === true ? colors.tint : colors.tertiaryLabel}
				name={value === true ? "circle-check" : "circle"}
				size={20}
			/>
		)
	}
	const empty = isEmptyPropertyValue(value)
	if (!empty && (baseType === "tags" || baseType === "select")) {
		return <Pills definition={definition} value={value} />
	}
	return (
		<Text
			numberOfLines={1}
			style={[styles.value, { color: empty ? colors.tertiaryLabel : colors.label }]}
		>
			{formatPropertyValue(definition, value)}
		</Text>
	)
}

interface PropertyRowProps {
	definition: PropertyDefinition
	onEditingChange: (editing: boolean) => void
	properties: NoteProperties
}

function TextValueField({
	definition,
	onDone,
	properties,
}: Pick<PropertyRowProps, "definition" | "properties"> & { onDone: () => void }) {
	const { colors } = useMobileColors()
	const [initial] = useState(() => propertyDraft(properties.persistedMeta[definition.key]))
	const draftRef = useRef(initial)
	const finish = useEffectEvent(() => {
		if (draftRef.current !== initial) {
			const problem = commitPropertyText(properties, definition, draftRef.current)
			if (problem) toast(problem)
		}
		onDone()
	})
	useEffect(() => () => finish(), [])
	return (
		<TextInput
			{...textInputProps(getBaseType(definition))}
			accessibilityLabel={definition.name}
			autoFocus
			defaultValue={initial}
			onBlur={onDone}
			onChangeText={(text) => {
				draftRef.current = text
			}}
			placeholder="Empty"
			placeholderTextColor={colors.tertiaryLabel}
			returnKeyType="done"
			selectionColor={colors.tint}
			style={[styles.value, styles.field, { color: colors.label }]}
		/>
	)
}

function TextValue({ definition, onEditingChange, properties }: PropertyRowProps) {
	const { colors } = useMobileColors()
	const [editing, setEditing] = useState(false)
	const value = properties.persistedMeta[definition.key]
	const href = getPropertyValueHref(definition.type, value)
	const change = (next: boolean) => {
		setEditing(next)
		onEditingChange(next)
	}
	if (editing) {
		return (
			<TextValueField
				definition={definition}
				onDone={() => change(false)}
				properties={properties}
			/>
		)
	}
	return (
		<>
			<Pressable
				accessibilityHint="Edits the value"
				accessibilityLabel={`${definition.name}, ${formatPropertyValue(definition, value)}`}
				accessibilityRole="button"
				onPress={() => change(true)}
				style={styles.valueButton}
			>
				<PropertyValue definition={definition} value={value} />
			</Pressable>
			{href ? (
				<Pressable
					accessibilityLabel={`Open ${definition.name}`}
					accessibilityRole="link"
					onPress={() => void getPlatform().app.openExternalUrl(href)}
					style={styles.openButton}
				>
					<SymbolIcon color={colors.secondaryLabel} name="external-link" size={18} />
				</Pressable>
			) : null}
		</>
	)
}

function PropertyEditorCell(props: PropertyRowProps) {
	const { definition, properties } = props
	const value = properties.resolvedMeta[definition.key]
	const label = `${definition.name}, ${formatPropertyValue(definition, value)}`
	const editor = propertyEditor(definition)
	if (editor === "text") return <TextValue {...props} />
	if (editor === "menu") {
		return (
			<View style={styles.valueMenu}>
				<ValueMenu
					accessibilityLabel={label}
					empty={isEmptyPropertyValue(value)}
					groups={buildValueMenu(properties, definition)}
					title={formatPropertyValue(definition, value)}
				>
					<PropertyValue definition={definition} value={value} />
				</ValueMenu>
			</View>
		)
	}
	const checkbox = editor === "checkbox"
	return (
		<Pressable
			accessibilityHint={checkbox ? undefined : "Edits the value"}
			accessibilityLabel={label}
			accessibilityRole={checkbox ? "checkbox" : "button"}
			accessibilityState={checkbox ? { checked: value === true } : undefined}
			onPress={() => {
				if (checkbox) {
					triggerSelectionHaptic()
					void properties.setValue(definition, value !== true)
					return
				}
				const route = routeForDefinition(definition)
				if (route && properties.filePath) {
					presentPropertyRoute(properties.filePath, route, { key: definition.key })
				}
			}}
			style={({ pressed }) => [styles.valueButton, pressed ? styles.pressed : null]}
		>
			<PropertyValue definition={definition} value={value} />
		</Pressable>
	)
}

/** The name opens the property itself, and the value is edited where it stands. */
function PropertyRow(props: PropertyRowProps) {
	const { colors } = useMobileColors()
	const { definition, properties } = props
	const { filePath } = properties
	return (
		<View style={styles.row}>
			<Pressable
				accessibilityHint="Renames, changes, or removes the property"
				accessibilityLabel={`${definition.name} settings`}
				accessibilityRole="button"
				onPress={() => {
					if (filePath) presentPropertyRoute(filePath, "edit", { key: definition.key })
				}}
				style={({ pressed }) => [styles.name, pressed ? styles.pressed : null]}
			>
				<SymbolIcon
					color={colors.secondaryLabel}
					name={getTypeIcon(definition.type).name}
					size={16}
				/>
				<Text numberOfLines={1} style={[styles.nameText, { color: colors.secondaryLabel }]}>
					{definition.name}
				</Text>
			</Pressable>
			<PropertyEditorCell {...props} />
		</View>
	)
}

export function NotePropertiesBlock({
	definitions,
	onEditingChange,
	properties,
}: {
	definitions: PropertyDefinition[]
	onEditingChange: (editing: boolean) => void
	properties: NoteProperties
}) {
	const { colors } = useMobileColors()
	const isCollapsed = useSyncExternalStore(subscribeCollapsed, getCollapsed, getCollapsed)
	const [expandedPath, setExpandedPath] = useState<string | null>(null)
	const filePath = properties.filePath
	if (!filePath || definitions.length === 0) return null
	const expanded = expandedPath === filePath
	const truncated = !expanded && definitions.length > PREVIEW_ROWS + 1
	const rows = truncated
		? definitions.filter(
				(definition, index) =>
					index < PREVIEW_ROWS || properties.revealedKeys.has(definition.key),
			)
		: definitions

	return (
		<View style={styles.block}>
			<View style={styles.header}>
				<Pressable
					accessibilityLabel={`Properties, ${definitions.length}`}
					accessibilityRole="button"
					accessibilityState={{ expanded: !isCollapsed }}
					onPress={() => {
						triggerSelectionHaptic()
						toggleCollapsed()
					}}
					style={styles.collapse}
				>
					<Text style={[styles.headerText, { color: colors.secondaryLabel }]}>
						{isCollapsed ? `Properties · ${definitions.length}` : "Properties"}
					</Text>
					<SymbolIcon
						color={colors.tertiaryLabel}
						name={isCollapsed ? "chevron-right" : "chevron-down"}
						size={11}
					/>
				</Pressable>
				{isCollapsed ? null : (
					<Pressable
						accessibilityLabel="Property settings"
						accessibilityRole="button"
						onPress={() => presentPropertyRoute(filePath)}
						style={({ pressed }) => [styles.settings, pressed ? styles.pressed : null]}
					>
						<SymbolIcon color={colors.secondaryLabel} name="slider-3" size={18} />
					</Pressable>
				)}
			</View>
			{isCollapsed ? null : (
				<>
					<View style={[styles.box, { borderColor: colors.border }]}>
						{rows.map((definition) => (
							<PropertyRow
								definition={definition}
								key={`${filePath}:${definition.key}`}
								onEditingChange={onEditingChange}
								properties={properties}
							/>
						))}
					</View>
					<View style={styles.footer}>
						<Pressable
							accessibilityRole="button"
							hitSlop={6}
							onPress={() => presentPropertyRoute(filePath, "add")}
							style={styles.footerButton}
						>
							<SymbolIcon color={colors.secondaryLabel} name="plus" size={14} />
							<Text style={[styles.footerText, { color: colors.secondaryLabel }]}>
								Add property
							</Text>
						</Pressable>
						{definitions.length > PREVIEW_ROWS + 1 ? (
							<Pressable
								accessibilityRole="button"
								hitSlop={6}
								onPress={() => setExpandedPath(expanded ? null : filePath)}
								style={styles.footerButton}
							>
								<Text style={[styles.footerText, { color: colors.secondaryLabel }]}>
									{expanded ? "Show less" : `Show all (${definitions.length})`}
								</Text>
							</Pressable>
						) : null}
					</View>
				</>
			)}
		</View>
	)
}

const ROW_FONT = IS_IOS ? 15 : 14
const INSET = 16

const styles = StyleSheet.create({
	block: {
		marginHorizontal: INSET,
		paddingBottom: 4,
	},
	box: {
		borderCurve: "continuous",
		borderRadius: 14,
		borderWidth: StyleSheet.hairlineWidth,
		paddingHorizontal: 4,
		paddingVertical: 2,
	},
	collapse: {
		alignItems: "center",
		flexDirection: "row",
		gap: 6,
		minHeight: 44,
		paddingRight: 24,
	},
	field: {
		alignSelf: "stretch",
		flex: 1,
		padding: 0,
	},
	footer: {
		alignItems: "center",
		flexDirection: "row",
		justifyContent: "space-between",
		minHeight: 36,
		paddingHorizontal: 10,
	},
	footerButton: {
		alignItems: "center",
		flexDirection: "row",
		gap: 6,
		minHeight: 32,
	},
	footerText: {
		fontSize: ROW_FONT,
		fontWeight: "500",
	},
	header: {
		alignItems: "center",
		flexDirection: "row",
		justifyContent: "space-between",
	},
	headerText: {
		fontSize: 13,
		fontWeight: "600",
	},
	more: {
		fontSize: 13,
		fontVariant: ["tabular-nums"],
	},
	name: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		minHeight: 44,
		paddingRight: 8,
		width: 124,
	},
	nameText: {
		flexShrink: 1,
		fontSize: 14,
		fontWeight: "500",
	},
	openButton: {
		alignItems: "center",
		height: 44,
		justifyContent: "center",
		width: 44,
	},
	pills: {
		alignItems: "center",
		flexDirection: "row",
		gap: 4,
		overflow: "hidden",
	},
	pressed: {
		opacity: 0.5,
	},
	row: {
		alignItems: "center",
		flexDirection: "row",
		minHeight: 44,
		paddingLeft: 10,
	},
	settings: {
		alignItems: "center",
		height: 44,
		justifyContent: "center",
		width: 44,
	},
	tag: {
		borderRadius: 11,
		flexShrink: 1,
		justifyContent: "center",
		minHeight: 22,
		paddingHorizontal: 8,
	},
	tagText: {
		fontSize: 13,
		fontWeight: "500",
	},
	value: {
		fontSize: ROW_FONT,
	},
	valueButton: {
		alignItems: "flex-start",
		flex: 1,
		justifyContent: "center",
		minHeight: 44,
		minWidth: 0,
		paddingRight: 10,
	},
	valueMenu: {
		flex: 1,
		minWidth: 0,
		paddingRight: 10,
	},
})
