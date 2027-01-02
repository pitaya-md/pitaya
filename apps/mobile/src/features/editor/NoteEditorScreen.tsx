import { type NativeStackNavigationProp, useIsFocused, useNavigation } from "expo-router"
import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react"
import {
	Keyboard,
	type KeyboardEvent,
	Platform,
	StyleSheet,
	Text,
	View,
	type ViewInstance,
} from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { NoteEditor } from "@/features/editor/NoteEditor"
import type { WritingContext } from "@/features/editor/noteEditors"
import { useMobileColors } from "@/hooks/useMobileColors"
import { getErrorMessage } from "@/utils/reportAppError"

type StackNavigation = NativeStackNavigationProp<Record<string, object | undefined>>

/** For a screen that came without a transition. */
const SETTLE_FALLBACK_MS = 2000
const IS_IOS = Platform.OS === "ios"

/** How much of the view the keyboard covers. On Android no screen shrinks for it. */
function useKeyboardCover(viewRef: RefObject<ViewInstance | null>): number {
	const [covered, setCovered] = useState(0)
	useEffect(() => {
		function show({ endCoordinates }: KeyboardEvent): void {
			viewRef.current?.measureInWindow((_x, y, _width, height) =>
				setCovered(Math.max(y + height - endCoordinates.screenY, 0)),
			)
		}
		const subscriptions = [
			Keyboard.addListener(IS_IOS ? "keyboardWillChangeFrame" : "keyboardDidShow", show),
			Keyboard.addListener(IS_IOS ? "keyboardWillHide" : "keyboardDidHide", () => setCovered(0)),
		]
		return () => {
			for (const subscription of subscriptions) subscription.remove()
		}
	}, [viewRef])
	return covered
}

/** Whether the screen and those around it stopped moving. */
function useIsSettled(): boolean {
	const navigation = useNavigation<StackNavigation>()
	const [isSettled, setIsSettled] = useState(false)
	useEffect(() => {
		const fallback = setTimeout(() => setIsSettled(true), SETTLE_FALLBACK_MS)
		const unsubscribers = [() => clearTimeout(fallback)]
		for (
			let current: StackNavigation | undefined = navigation;
			current;
			current = current.getParent<StackNavigation | undefined>()
		) {
			unsubscribers.push(
				current.addListener("transitionStart", () => setIsSettled(false)),
				current.addListener("transitionEnd", (event) => {
					if (!event.data?.closing) setIsSettled(true)
				}),
			)
		}
		return () => {
			for (const unsubscribe of unsubscribers) unsubscribe()
		}
	}, [navigation])
	return isSettled
}

interface NoteEditorScreenProps {
	/** Stands above the text and scrolls with it. */
	above?: ReactNode
	/** Floats over the start of the note, on a screen without a bar of its own. */
	bar?: { content: ReactNode; height: number }
	bottom?: ReactNode
	filePath: string | null
	onScrolled?: (offset: number) => void
	onWritingContext?: (context: WritingContext) => void
	/** Fills what `bottom` leaves of the note. */
	overlay?: ReactNode
	top?: ReactNode
}

export function NoteEditorScreen({
	above,
	bar,
	bottom,
	filePath,
	onScrolled,
	onWritingContext,
	overlay,
	top,
}: NoteEditorScreenProps) {
	const insets = useSafeAreaInsets()
	const { colors } = useMobileColors()
	const rootRef = useRef<ViewInstance>(null)
	const keyboardCover = useKeyboardCover(rootRef)
	const isInFront = useIsFocused()
	const isSettled = useIsSettled()
	const [bottomHeight, setBottomHeight] = useState(0)
	const [unreadable, setUnreadable] = useState<{ filePath: string; reason: string } | null>(null)
	const problem =
		filePath === null
			? "No note was selected."
			: unreadable?.filePath === filePath
				? unreadable.reason
				: null

	return (
		<View
			collapsable={false}
			ref={rootRef}
			style={[
				styles.root,
				{
					backgroundColor: colors.background,
					paddingBottom: keyboardCover,
					paddingTop: bar ? insets.top : 0,
				},
			]}
		>
			{top}
			<View style={styles.editorFrame}>
				{filePath === null || problem ? (
					<View style={[styles.unreadable, { paddingTop: bar?.height }]}>
						{above}
						<View style={styles.messageFrame}>
							<Text selectable style={[styles.messageTitle, { color: colors.label }]}>
								Could not open note
							</Text>
							<Text selectable style={[styles.messageBody, { color: colors.secondaryLabel }]}>
								{problem}
							</Text>
						</View>
					</View>
				) : (
					<NoteEditor
						above={above}
						coveredAbove={bar?.height ?? 0}
						coveredBelow={bottomHeight}
						filePath={filePath}
						isInFront={isInFront}
						isSettled={isSettled}
						onScrolled={onScrolled}
						onUnreadable={(error) => setUnreadable({ filePath, reason: getErrorMessage(error) })}
						onWritingContext={onWritingContext}
					/>
				)}
				{bar?.content}
				{overlay ? (
					<View style={[styles.overlay, { bottom: bottomHeight }]}>{overlay}</View>
				) : null}
				<View
					onLayout={({ nativeEvent }) => setBottomHeight(nativeEvent.layout.height)}
					pointerEvents="box-none"
					style={styles.bottom}
				>
					{bottom}
				</View>
			</View>
		</View>
	)
}

const styles = StyleSheet.create({
	bottom: {
		bottom: 0,
		left: 0,
		position: "absolute",
		right: 0,
	},
	editorFrame: {
		flex: 1,
		minHeight: 0,
	},
	messageBody: {
		fontSize: 16,
		lineHeight: 22,
		textAlign: "center",
	},
	messageFrame: {
		alignItems: "center",
		flex: 1,
		gap: 8,
		justifyContent: "center",
		padding: 24,
	},
	messageTitle: {
		fontSize: 22,
		fontWeight: "700",
		letterSpacing: 0,
		lineHeight: 28,
		textAlign: "center",
	},
	overlay: {
		left: 0,
		position: "absolute",
		right: 0,
		top: 0,
	},
	root: {
		flex: 1,
	},
	unreadable: {
		flex: 1,
	},
})
