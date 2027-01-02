import { useState } from "react"
import {
	ActivityIndicator,
	Pressable,
	ScrollView,
	StyleSheet,
	Text,
	TextInput,
	View,
} from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { PitayaLogo } from "@/components/ui/PitayaLogo"
import type {
	StepAction,
	StepChoiceProps,
	StepCodeProps,
	StepFieldProps,
	StepNoteProps,
	StepScreenProps,
	StepSpinnerProps,
	StepToggleProps,
} from "@/components/ui/stepScreenTypes"
import { SymbolIcon } from "@/components/ui/Symbol"
import { useKeyboardHeight } from "@/hooks/useKeyboardHeight"
import { useMobileColors } from "@/hooks/useMobileColors"

function PrimaryButton({ busy = false, disabled = false, label, onPress }: StepAction) {
	const { colors } = useMobileColors()
	const inactive = disabled || busy
	return (
		<Pressable
			accessibilityRole="button"
			accessibilityState={{ busy, disabled: inactive }}
			disabled={inactive}
			onPress={onPress}
			style={({ pressed }) => [
				styles.primary,
				{ backgroundColor: colors.tintFill, opacity: inactive ? 0.4 : pressed ? 0.7 : 1 },
			]}
		>
			{busy ? <ActivityIndicator color={colors.onTint} /> : null}
			<Text style={[styles.primaryLabel, { color: colors.onTint }]}>{label}</Text>
		</Pressable>
	)
}

function Links({ links }: { links: StepAction[] }) {
	const { colors } = useMobileColors()
	return links.map((link) => (
		<Pressable
			accessibilityRole="button"
			disabled={link.disabled}
			key={link.label}
			onPress={link.onPress}
			style={({ pressed }) => [
				styles.link,
				{ opacity: link.disabled ? 0.4 : pressed ? 0.5 : 1 },
			]}
		>
			<Text style={[styles.linkLabel, { color: colors.tint }]}>{link.label}</Text>
		</Pressable>
	))
}

export function StepScreen({
	children,
	inSheet = false,
	links = [],
	message,
	logo = false,
	primary,
	symbol,
	title,
}: StepScreenProps) {
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const keyboardHeight = useKeyboardHeight()
	return (
		<View style={[styles.root, { backgroundColor: colors.groupedBackground }]}>
			<ScrollView
				contentContainerStyle={[
					styles.content,
					inSheet && styles.contentInSheet,
					logo && { paddingTop: insets.top + 24 },
				]}
				keyboardShouldPersistTaps="handled"
			>
				{logo ? (
					<PitayaLogo />
				) : symbol ? (
					<SymbolIcon color={colors.tint} name={symbol.name} size={48} style={styles.symbol} />
				) : null}
				<Text accessibilityRole="header" style={[styles.title, { color: colors.label }]}>
					{title}
				</Text>
				{message ? (
					<Text style={[styles.message, { color: colors.secondaryLabel }]}>{message}</Text>
				) : null}
				<View style={styles.children}>
					{children}
					{inSheet ? <Links links={links} /> : null}
				</View>
			</ScrollView>
			<View style={[styles.actions, { paddingBottom: insets.bottom + keyboardHeight + 12 }]}>
				{primary ? <PrimaryButton {...primary} /> : null}
				{inSheet ? null : <Links links={links} />}
			</View>
		</View>
	)
}

export function StepField({
	autoFocus = false,
	defaultValue,
	error,
	onChangeText,
	onSubmit,
	placeholder,
	secure = false,
}: StepFieldProps) {
	const { colors } = useMobileColors()
	const [initialValue] = useState(defaultValue)
	return (
		<View style={styles.field}>
			<TextInput
				accessibilityLabel={placeholder}
				autoCapitalize="none"
				autoComplete={secure ? "current-password" : "off"}
				autoCorrect={false}
				autoFocus={autoFocus}
				defaultValue={initialValue}
				onChangeText={onChangeText}
				onSubmitEditing={onSubmit}
				placeholder={placeholder}
				placeholderTextColor={colors.secondaryLabel}
				returnKeyType="go"
				secureTextEntry={secure}
				style={[styles.input, { backgroundColor: colors.cell, color: colors.label }]}
			/>
			{error ? (
				<Text accessibilityRole="alert" style={[styles.error, { color: colors.destructiveText }]}>
					{error}
				</Text>
			) : null}
		</View>
	)
}

export function StepCode({ value }: StepCodeProps) {
	const { colors } = useMobileColors()
	return (
		<Text selectable style={[styles.code, { backgroundColor: colors.cell, color: colors.label }]}>
			{value}
		</Text>
	)
}

export function StepChoice({
	detail,
	disabled = false,
	onPress,
	selected = false,
	symbol,
	title,
}: StepChoiceProps) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityRole={onPress ? "button" : "text"}
			accessibilityState={{ disabled, selected }}
			disabled={disabled || !onPress}
			onPress={onPress}
			style={({ pressed }) => [
				styles.choice,
				{ backgroundColor: colors.cell, opacity: disabled ? 0.4 : pressed ? 0.7 : 1 },
			]}
		>
			{symbol ? <SymbolIcon color={colors.tint} name={symbol.name} size={22} /> : null}
			<View style={styles.choiceText}>
				<Text style={[styles.choiceTitle, { color: colors.label }]}>{title}</Text>
				{detail ? (
					<Text style={[styles.choiceDetail, { color: colors.secondaryLabel }]}>{detail}</Text>
				) : null}
			</View>
			{selected ? <SymbolIcon color={colors.tint} name="check" size={18} /> : null}
		</Pressable>
	)
}

export function StepNote({ children }: StepNoteProps) {
	const { colors } = useMobileColors()
	return <Text style={[styles.note, { color: colors.secondaryLabel }]}>{children}</Text>
}

export function StepSpinner({ label }: StepSpinnerProps) {
	const { colors } = useMobileColors()
	return (
		<View style={styles.spinner}>
			<ActivityIndicator color={colors.tint} />
			<Text style={[styles.choiceDetail, { color: colors.secondaryLabel }]}>{label}</Text>
		</View>
	)
}

export function StepToggle({ label, onValueChange, value }: StepToggleProps) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			accessibilityRole="switch"
			accessibilityState={{ checked: value }}
			onPress={() => onValueChange(!value)}
			style={[styles.toggle, { backgroundColor: colors.cell }]}
		>
			<Text style={[styles.toggleLabel, { color: colors.label }]}>{label}</Text>
			<View style={[styles.track, { backgroundColor: value ? colors.tintFill : colors.separator }]}>
				<View
					style={[styles.thumb, { backgroundColor: colors.onTint }, value ? styles.thumbOn : null]}
				/>
			</View>
		</Pressable>
	)
}

const styles = StyleSheet.create({
	actions: {
		gap: 4,
		paddingHorizontal: 24,
		paddingTop: 8,
	},
	children: {
		alignSelf: "stretch",
		gap: 12,
		paddingTop: 8,
	},
	code: {
		borderRadius: 12,
		fontFamily: "monospace",
		fontSize: 17,
		lineHeight: 26,
		overflow: "hidden",
		padding: 16,
		textAlign: "center",
	},
	choice: {
		alignItems: "center",
		borderRadius: 12,
		flexDirection: "row",
		gap: 12,
		minHeight: 52,
		paddingHorizontal: 16,
		paddingVertical: 10,
	},
	choiceDetail: {
		fontSize: 13,
		lineHeight: 18,
	},
	choiceText: {
		flex: 1,
		gap: 2,
	},
	choiceTitle: {
		fontSize: 17,
	},
	content: {
		alignItems: "center",
		flexGrow: 1,
		gap: 16,
		justifyContent: "center",
		paddingBottom: 16,
		paddingHorizontal: 24,
		paddingTop: 24,
	},
	contentInSheet: {
		justifyContent: "flex-start",
	},
	error: {
		fontSize: 13,
		lineHeight: 18,
		paddingHorizontal: 16,
	},
	field: {
		gap: 8,
	},
	input: {
		borderRadius: 12,
		fontSize: 17,
		minHeight: 50,
		paddingHorizontal: 16,
	},
	link: {
		alignItems: "center",
		justifyContent: "center",
		minHeight: 44,
	},
	linkLabel: {
		fontSize: 17,
	},
	note: {
		fontSize: 13,
		lineHeight: 18,
		textAlign: "center",
	},
	message: {
		fontSize: 17,
		lineHeight: 22,
		textAlign: "center",
	},
	primary: {
		alignItems: "center",
		borderRadius: 14,
		flexDirection: "row",
		gap: 8,
		justifyContent: "center",
		minHeight: 50,
		paddingHorizontal: 16,
	},
	primaryLabel: {
		fontSize: 17,
		fontWeight: "600",
	},
	root: {
		flex: 1,
	},
	spinner: {
		alignItems: "center",
		flexDirection: "row",
		gap: 8,
		justifyContent: "center",
	},
	symbol: {
		marginBottom: 4,
	},
	thumb: {
		borderRadius: 14,
		height: 27,
		width: 27,
	},
	thumbOn: {
		transform: [{ translateX: 20 }],
	},
	title: {
		fontSize: 34,
		fontWeight: "700",
		textAlign: "center",
	},
	toggle: {
		alignItems: "center",
		borderRadius: 12,
		flexDirection: "row",
		gap: 12,
		minHeight: 52,
		paddingHorizontal: 16,
		paddingVertical: 10,
	},
	toggleLabel: {
		flex: 1,
		fontSize: 17,
	},
	track: {
		borderRadius: 16,
		height: 31,
		padding: 2,
		width: 51,
	},
})
