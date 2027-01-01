import { getPlatform } from "@pitaya/platform"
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
import { propertyIcon, routeForBase } from "@/features/properties/propertyPresentation"
import { presentPropertyRoute } from "@/features/properties/propertyRoutes"
import type { NoteProperties } from "@/features/properties/useNoteProperties"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { NoteProperty, PropertyBase } from "@/platform/properties"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"
/** The decimal pad of the iPhone has no minus sign. */
const NUMBER_KEYBOARD = IS_IOS ? "numbers-and-punctuation" : "decimal-pad"
const PREVIEW_ROWS = 4
const MAX_PILLS = 3

function textInputProps(base: PropertyBase): TextInputProps {
	const exact: TextInputProps = { autoCapitalize: "none", autoCorrect: false }
	switch (base) {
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

function Pills({ base, values }: NoteProperty) {
	const { colors } = useMobileColors()
	const shown = values.slice(0, MAX_PILLS)
	return (
		<View style={styles.pills}>
			{shown.map((item) =>
				base === "tags" ? (
					<View key={item.id} style={[styles.tag, { backgroundColor: colors.tagBackground }]}>
						<Text numberOfLines={1} style={[styles.tagText, { color: colors.tagText }]}>
							#{item.label}
						</Text>
					</View>
				) : (
					<OptionPill key={item.id} option={item} />
				),
			)}
			{values.length > shown.length ? (
				<Text style={[styles.more, { color: colors.secondaryLabel }]}>
					+{values.length - shown.length}
				</Text>
			) : null}
		</View>
	)
}

function PropertyValue({ property }: { property: NoteProperty }) {
	const { colors } = useMobileColors()
	const { base, isChecked, text, values } = property
	if (base === "checkbox") {
		return (
			<SymbolIcon
				color={isChecked ? colors.tint : colors.tertiaryLabel}
				name={isChecked ? "circle-check" : "circle"}
				size={20}
			/>
		)
	}
	if (values.length > 0 && (base === "tags" || base === "select")) return <Pills {...property} />
	return (
		<Text
			numberOfLines={1}
			style={[styles.value, { color: text ? colors.label : colors.tertiaryLabel }]}
		>
			{text || "Empty"}
		</Text>
	)
}

interface PropertyRowProps {
	onEditingChange: (editing: boolean) => void
	properties: NoteProperties
	property: NoteProperty
}

function TextValueField({
	onDone,
	properties,
	property,
}: Pick<PropertyRowProps, "properties" | "property"> & { onDone: () => void }) {
	const { colors } = useMobileColors()
	const [initial] = useState(property.draft)
	const draftRef = useRef(initial)
	const finish = useEffectEvent(() => {
		if (draftRef.current !== initial) {
			void properties.type(property, draftRef.current).then((problem) => {
				if (problem) toast(problem)
			})
		}
		onDone()
	})
	useEffect(() => () => finish(), [])
	return (
		<TextInput
			{...textInputProps(property.base)}
			accessibilityLabel={property.name}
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

function TextValue({ onEditingChange, properties, property }: PropertyRowProps) {
	const { colors } = useMobileColors()
	const [editing, setEditing] = useState(false)
	const { link } = property
	const change = (next: boolean) => {
		setEditing(next)
		onEditingChange(next)
	}
	if (editing) {
		return (
			<TextValueField onDone={() => change(false)} properties={properties} property={property} />
		)
	}
	return (
		<>
			<Pressable
				accessibilityHint="Edits the value"
				accessibilityLabel={`${property.name}, ${property.text || "Empty"}`}
				accessibilityRole="button"
				onPress={() => change(true)}
				style={styles.valueButton}
			>
				<PropertyValue property={property} />
			</Pressable>
			{link ? (
				<Pressable
					accessibilityLabel={`Open ${property.name}`}
					accessibilityRole="link"
					onPress={() => void getPlatform().app.openExternalUrl(link)}
					style={styles.openButton}
				>
					<SymbolIcon color={colors.secondaryLabel} name="external-link" size={18} />
				</Pressable>
			) : null}
		</>
	)
}

function PropertyEditorCell(props: PropertyRowProps) {
	const { properties, property } = props
	const title = property.text || "Empty"
	const label = `${property.name}, ${title}`
	const editor = propertyEditor(property)
	if (editor === "text") return <TextValue {...props} />
	if (editor === "menu") {
		return (
			<View style={styles.valueMenu}>
				<ValueMenu
					accessibilityLabel={label}
					empty={!property.text}
					groups={buildValueMenu(properties, property)}
					title={title}
				>
					<PropertyValue property={property} />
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
			accessibilityState={checkbox ? { checked: property.isChecked } : undefined}
			onPress={() => {
				if (checkbox) {
					triggerSelectionHaptic()
					void properties.edit(property, { set: !property.isChecked })
					return
				}
				const route = routeForBase(property.base)
				if (route && properties.filePath) {
					presentPropertyRoute(properties.filePath, route, { key: property.key })
				}
			}}
			style={({ pressed }) => [styles.valueButton, pressed ? styles.pressed : null]}
		>
			<PropertyValue property={property} />
		</Pressable>
	)
}

/** The name opens the property itself, and the value is edited where it stands. */
function PropertyRow(props: PropertyRowProps) {
	const { colors } = useMobileColors()
	const { properties, property } = props
	const { filePath } = properties
	return (
		<View style={styles.row}>
			<Pressable
				accessibilityHint="Renames, changes, or removes the property"
				accessibilityLabel={`${property.name} settings`}
				accessibilityRole="button"
				onPress={() => {
					if (filePath) presentPropertyRoute(filePath, "edit", { key: property.key })
				}}
				style={({ pressed }) => [styles.name, pressed ? styles.pressed : null]}
			>
				<SymbolIcon
					color={colors.secondaryLabel}
					name={propertyIcon(property).name}
					size={16}
				/>
				<Text numberOfLines={1} style={[styles.nameText, { color: colors.secondaryLabel }]}>
					{property.name}
				</Text>
			</Pressable>
			<PropertyEditorCell {...props} />
		</View>
	)
}

export function NotePropertiesBlock({
	onEditingChange,
	properties,
}: {
	onEditingChange: (editing: boolean) => void
	properties: NoteProperties
}) {
	const { colors } = useMobileColors()
	const isCollapsed = useSyncExternalStore(subscribeCollapsed, getCollapsed, getCollapsed)
	const [expandedPath, setExpandedPath] = useState<string | null>(null)
	const { filePath, shown } = properties
	if (!filePath || shown.length === 0) return null
	const expanded = expandedPath === filePath
	const truncated = !expanded && shown.length > PREVIEW_ROWS + 1
	const rows = truncated
		? shown.filter(
				({ key }, index) => index < PREVIEW_ROWS || properties.revealedKeys.has(key),
			)
		: shown

	return (
		<View style={styles.block}>
			<View style={styles.header}>
				<Pressable
					accessibilityLabel={`Properties, ${shown.length}`}
					accessibilityRole="button"
					accessibilityState={{ expanded: !isCollapsed }}
					onPress={() => {
						triggerSelectionHaptic()
						toggleCollapsed()
					}}
					style={styles.collapse}
				>
					<Text style={[styles.headerText, { color: colors.secondaryLabel }]}>
						{isCollapsed ? `Properties · ${shown.length}` : "Properties"}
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
						{rows.map((property) => (
							<PropertyRow
								key={`${filePath}:${property.key}`}
								onEditingChange={onEditingChange}
								properties={properties}
								property={property}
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
						{shown.length > PREVIEW_ROWS + 1 ? (
							<Pressable
								accessibilityRole="button"
								hitSlop={6}
								onPress={() => setExpandedPath(expanded ? null : filePath)}
								style={styles.footerButton}
							>
								<Text style={[styles.footerText, { color: colors.secondaryLabel }]}>
									{expanded ? "Show less" : `Show all (${shown.length})`}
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
