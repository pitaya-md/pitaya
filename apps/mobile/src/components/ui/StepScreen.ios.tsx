import {
	Button,
	Host,
	HStack,
	Image,
	ProgressView,
	RNHostView,
	ScrollView,
	SecureField,
	Text,
	TextField,
	Toggle,
	useNativeState,
	VStack,
} from "@expo/ui/swift-ui"
import {
	accessibilityHidden,
	autocorrectionDisabled,
	background,
	buttonStyle,
	controlSize,
	disabled as disabledModifier,
	fixedSize,
	font,
	foregroundStyle,
	frame,
	multilineTextAlignment,
	onSubmit as onSubmitModifier,
	padding,
	scrollDismissesKeyboard,
	shapes,
	submitLabel,
	textContentType,
	textInputAutocapitalization,
	textSelection,
	tint,
} from "@expo/ui/swift-ui/modifiers"
import { Image as Logo, Platform } from "react-native"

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
import { useMobileColors } from "@/hooks/useMobileColors"

const IS_LIQUID_GLASS = Number.parseInt(String(Platform.Version), 10) >= 26
const FULL_WIDTH = 10000
const WRAPS = fixedSize({ horizontal: false, vertical: true })

function PrimaryButton({ busy = false, disabled = false, label, onPress }: StepAction) {
	const { colors } = useMobileColors()
	return (
		<Button
			modifiers={[
				buttonStyle(IS_LIQUID_GLASS ? "glassProminent" : "borderedProminent"),
				controlSize("large"),
				tint(colors.tintFill),
				disabledModifier(disabled || busy),
			]}
			onPress={onPress}
		>
			<HStack modifiers={[frame({ maxWidth: FULL_WIDTH })]} spacing={8}>
				{busy ? <ProgressView /> : null}
				<Text
					modifiers={[
						font({ weight: "semibold" }),
						foregroundStyle(disabled || busy ? colors.secondaryLabel : colors.onTint),
					]}
				>
					{label}
				</Text>
			</HStack>
		</Button>
	)
}

export function StepScreen({
	children,
	links = [],
	message,
	logo = false,
	primary,
	symbol,
	title,
}: StepScreenProps) {
	const { colors, scheme } = useMobileColors()
	return (
		<Host colorScheme={scheme} style={{ flex: 1 }} useViewportSizeMeasurement>
			<VStack modifiers={[tint(colors.tint), background(colors.groupedBackground)]} spacing={0}>
				<ScrollView modifiers={[scrollDismissesKeyboard("interactively")]}>
					<VStack
						modifiers={[
							padding({ bottom: 16, horizontal: 24, top: 24 }),
							frame({ maxWidth: FULL_WIDTH }),
						]}
						spacing={16}
					>
						{logo ? (
							<RNHostView matchContents>
								<Logo
									accessibilityIgnoresInvertColors
									source={require("../../../assets/images/logo-glow.png")}
									style={{ height: 72, width: 72 }}
								/>
							</RNHostView>
						) : symbol ? (
							<Image
								color={colors.tint}
								modifiers={[accessibilityHidden()]}
								size={48}
								systemName={symbol.sf}
							/>
						) : null}
						<Text
							modifiers={[
								font({ textStyle: "largeTitle", weight: "bold" }),
								foregroundStyle(colors.label),
								multilineTextAlignment("center"),
								WRAPS,
							]}
						>
							{title}
						</Text>
						{message ? (
							<Text
								modifiers={[
									foregroundStyle(colors.secondaryLabel),
									multilineTextAlignment("center"),
									WRAPS,
								]}
							>
								{message}
							</Text>
						) : null}
						<VStack modifiers={[padding({ top: 8 }), frame({ maxWidth: FULL_WIDTH })]} spacing={12}>
							{children}
						</VStack>
					</VStack>
				</ScrollView>
				<VStack modifiers={[padding({ bottom: 12, horizontal: 24, top: 8 })]} spacing={16}>
					{primary ? <PrimaryButton {...primary} /> : null}
					{links.map((link) => (
						<Button
							key={link.label}
							label={link.label}
							modifiers={[buttonStyle("borderless"), disabledModifier(link.disabled ?? false)]}
							onPress={link.onPress}
						/>
					))}
				</VStack>
			</VStack>
		</Host>
	)
}

export function StepField({
	autoFocus = false,
	error,
	onChangeText,
	onSubmit,
	placeholder,
	secure = false,
}: StepFieldProps) {
	const { colors } = useMobileColors()
	const text = useNativeState("")
	const modifiers = [
		textInputAutocapitalization("never"),
		autocorrectionDisabled(true),
		...(secure ? [textContentType("password")] : []),
		submitLabel("go"),
		...(onSubmit ? [onSubmitModifier(onSubmit)] : []),
		foregroundStyle(colors.label),
		padding({ horizontal: 16, vertical: 14 }),
		background(colors.cell, shapes.roundedRectangle({ cornerRadius: 12 })),
	]
	const Field = secure ? SecureField : TextField
	return (
		<VStack alignment="leading" spacing={8}>
			<Field
				autoFocus={autoFocus}
				modifiers={modifiers}
				onTextChange={onChangeText}
				placeholder={placeholder}
				text={text}
			/>
			{error ? (
				<Text
					modifiers={[
						font({ textStyle: "footnote" }),
						foregroundStyle(colors.destructiveText),
						padding({ horizontal: 16 }),
						WRAPS,
					]}
				>
					{error}
				</Text>
			) : null}
		</VStack>
	)
}

export function StepCode({ value }: StepCodeProps) {
	const { colors } = useMobileColors()
	return (
		<Text
			modifiers={[
				font({ design: "monospaced", textStyle: "body" }),
				foregroundStyle(colors.label),
				multilineTextAlignment("center"),
				textSelection(true),
				WRAPS,
				padding({ all: 16 }),
				frame({ maxWidth: FULL_WIDTH }),
				background(colors.cell, shapes.roundedRectangle({ cornerRadius: 12 })),
			]}
		>
			{value}
		</Text>
	)
}

export function StepToggle({ label, onValueChange, value }: StepToggleProps) {
	const { colors } = useMobileColors()
	return (
		<Toggle
			isOn={value}
			label={label}
			modifiers={[
				tint(colors.tintFill),
				foregroundStyle(colors.label),
				padding({ horizontal: 16, vertical: 12 }),
				background(colors.cell, shapes.roundedRectangle({ cornerRadius: 12 })),
			]}
			onIsOnChange={onValueChange}
		/>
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
		<Button
			modifiers={[
				buttonStyle("plain"),
				disabledModifier(disabled),
				frame({ maxWidth: FULL_WIDTH }),
			]}
			onPress={onPress}
		>
			<HStack
				modifiers={[
					padding({ horizontal: 16, vertical: 12 }),
					frame({ maxWidth: FULL_WIDTH }),
					background(colors.cell, shapes.roundedRectangle({ cornerRadius: 12 })),
				]}
				spacing={12}
			>
				{symbol ? <Image color={colors.tint} size={22} systemName={symbol.sf} /> : null}
				<VStack alignment="leading" spacing={2}>
					<Text modifiers={[foregroundStyle(colors.label), WRAPS]}>{title}</Text>
					{detail ? (
						<Text
							modifiers={[
								font({ textStyle: "footnote" }),
								foregroundStyle(colors.secondaryLabel),
								WRAPS,
							]}
						>
							{detail}
						</Text>
					) : null}
				</VStack>
				{selected ? <Image color={colors.tint} size={18} systemName="checkmark" /> : null}
			</HStack>
		</Button>
	)
}

export function StepNote({ children }: StepNoteProps) {
	const { colors } = useMobileColors()
	return (
		<Text
			modifiers={[
				font({ textStyle: "footnote" }),
				foregroundStyle(colors.secondaryLabel),
				multilineTextAlignment("center"),
				WRAPS,
			]}
		>
			{children}
		</Text>
	)
}

export function StepSpinner({ label }: StepSpinnerProps) {
	const { colors } = useMobileColors()
	return (
		<HStack spacing={8}>
			<ProgressView />
			<Text modifiers={[foregroundStyle(colors.secondaryLabel)]}>{label}</Text>
		</HStack>
	)
}
