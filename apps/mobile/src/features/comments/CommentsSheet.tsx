import { Stack } from "expo-router"
import { useState } from "react"
import {
	FlatList,
	KeyboardAvoidingView,
	Platform,
	Pressable,
	StyleSheet,
	Text,
	TextInput,
	View,
} from "react-native"
import { useSafeAreaInsets } from "react-native-safe-area-context"

import { Avatar } from "@/components/ui/Avatar"
import { EmptyState } from "@/components/ui/EmptyState"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import { SymbolIcon } from "@/components/ui/Symbol"
import type { CollabPerson } from "@/features/collab/collabTypes"
import {
	authorOf,
	formatCommentTime,
	listMentionCandidates,
} from "@/features/comments/commentLabels"
import { replyToComment, resolveComment, useComments } from "@/features/comments/commentsStore"
import { SendButton } from "@/features/comments/SendButton"
import { toast } from "@/features/feedback/useToast"
import { dismissSheet } from "@/features/navigation/routes"
import { useSheetFilePath } from "@/features/note/noteSheetParams"
import { useKeyboardHeight } from "@/hooks/useKeyboardHeight"
import { useMobileColors } from "@/hooks/useMobileColors"
import type { CommentMessage, CommentPart, CommentThread } from "@/platform/comments"
import { triggerSelectionHaptic } from "@/utils/haptics"
import { getErrorMessage } from "@/utils/reportAppError"

const IS_IOS = Platform.OS === "ios"
const MENTION_QUERY = /@([^@\s]*)$/

function CommentBody({ parts }: { parts: CommentPart[] }) {
	const { colors } = useMobileColors()
	return (
		<Text style={[styles.body, { color: colors.label }]}>
			{parts.map((part, index) =>
				part.isMention ? (
					<Text key={index} style={[styles.mention, { color: colors.tint }]}>
						{`@${part.text}`}
					</Text>
				) : (
					part.text
				),
			)}
		</Text>
	)
}

function Message({ message }: { message: CommentMessage }) {
	const { colors } = useMobileColors()
	const author = authorOf(message.authorId)
	return (
		<View style={styles.message}>
			<Avatar name={author.name} size={26} tint={author.tint} />
			<View style={styles.messageBody}>
				<Text style={[styles.meta, { color: colors.secondaryLabel }]}>
					<Text style={[styles.author, { color: colors.label }]}>{author.name}</Text>
					{`  ${formatCommentTime(message.createdAt)}`}
				</Text>
				<CommentBody parts={message.parts} />
			</View>
		</View>
	)
}

function MentionList({
	candidates,
	onPick,
}: {
	candidates: CollabPerson[]
	onPick: (person: CollabPerson) => void
}) {
	const { colors } = useMobileColors()
	if (candidates.length === 0) return null
	return (
		<View
			style={[styles.mentions, { backgroundColor: colors.elevated, borderColor: colors.separator }]}
		>
			{candidates.map((person) => (
				<Pressable
					accessibilityRole="button"
					android_ripple={{ color: colors.hover }}
					key={person.id}
					onPress={() => onPick(person)}
					style={({ pressed }) => [
						styles.mentionRow,
						{ backgroundColor: pressed && IS_IOS ? colors.hover : "transparent" },
					]}
				>
					<Avatar name={person.name} size={24} tint={person.tint} />
					<Text numberOfLines={1} style={[styles.mentionName, { color: colors.label }]}>
						{person.name}
					</Text>
				</Pressable>
			))}
		</View>
	)
}

function Composer({ filePath, thread }: { filePath: string; thread: CommentThread }) {
	const { colors } = useMobileColors()
	const insets = useSafeAreaInsets()
	const keyboardHeight = useKeyboardHeight()
	const spaceBelow = IS_IOS ? 12 : 12 + insets.bottom + keyboardHeight
	const [draft, setDraft] = useState("")
	const mentionMatch = MENTION_QUERY.exec(draft)
	const query = mentionMatch?.[1]?.toLocaleLowerCase() ?? null
	const candidates =
		query === null
			? []
			: listMentionCandidates().filter((person) => person.name.toLocaleLowerCase().includes(query))

	const pick = (person: CollabPerson) => {
		triggerSelectionHaptic()
		setDraft((current) => current.replace(MENTION_QUERY, `@${person.name} `))
	}

	const send = () => {
		const value = draft.trim()
		if (!value) return
		setDraft("")
		replyToComment(filePath, thread.id, value).catch((error) => {
			setDraft((current) => current || value)
			toast(getErrorMessage(error))
		})
	}

	return (
		<View
			style={[
				styles.composer,
				{ borderTopColor: colors.separator, paddingBottom: spaceBelow },
			]}
		>
			<MentionList candidates={candidates} onPick={pick} />
			<View style={styles.composerRow}>
				<TextInput
					accessibilityLabel="Reply"
					multiline
					onChangeText={setDraft}
					placeholder="Reply, @ to mention"
					placeholderTextColor={colors.placeholder}
					style={[styles.input, { backgroundColor: colors.fill, color: colors.label }]}
					value={draft}
				/>
				<SendButton disabled={!draft.trim()} onPress={send} />
			</View>
		</View>
	)
}

function ThreadCard({
	filePath,
	onSelect,
	selected,
	thread,
}: {
	filePath: string
	onSelect: () => void
	selected: boolean
	thread: CommentThread
}) {
	const { colors } = useMobileColors()
	return (
		<Pressable
			onPress={onSelect}
			style={[
				styles.card,
				{
					backgroundColor: colors.cell,
					borderColor: selected ? colors.accentBorder : "transparent",
					opacity: thread.isResolved ? 0.6 : 1,
				},
			]}
		>
			<View style={styles.cardHeader}>
				<View style={[styles.quote, { borderLeftColor: colors.warning }]}>
					<Text numberOfLines={2} style={[styles.quoteText, { color: colors.secondaryLabel }]}>
						{thread.quote}
					</Text>
				</View>
				<Pressable
					accessibilityLabel={thread.isResolved ? "Reopen thread" : "Resolve thread"}
					accessibilityRole="button"
					hitSlop={8}
					onPress={() => {
						triggerSelectionHaptic()
						resolveComment(filePath, thread.id, !thread.isResolved).catch((error) =>
							toast(getErrorMessage(error)),
						)
					}}
				>
					<SymbolIcon
						color={colors.tint}
						name={
							thread.isResolved
								? "undo"
								: "circle-check"
						}
						size={24}
					/>
				</Pressable>
			</View>
			{thread.messages.map((message) => (
				<Message key={message.id} message={message} />
			))}
		</Pressable>
	)
}

export function CommentsSheet() {
	const { colors } = useMobileColors()
	const filePath = useSheetFilePath()
	const threads = useComments(filePath)
	const [selectedId, setSelectedId] = useState<string | null>(null)
	const selected =
		threads.find((thread) => thread.id === selectedId && !thread.isResolved) ??
		threads.find((thread) => !thread.isResolved) ??
		null

	return (
		<>
			<Stack.Screen
				options={{
					title: "Comments",
					headerLeft: IS_IOS
						? undefined
						: () => (
								<HeaderIconButton
									accessibilityLabel="Close"
									icon={{ name: "close", sf: "xmark" }}
									onPress={dismissSheet}
								/>
							),
				}}
			/>
			{IS_IOS ? (
				<Stack.Toolbar placement="right">
					<Stack.Toolbar.Button onPress={dismissSheet} variant="done">
						Done
					</Stack.Toolbar.Button>
				</Stack.Toolbar>
			) : null}
			<KeyboardAvoidingView
				behavior={IS_IOS ? "padding" : undefined}
				style={[styles.root, { backgroundColor: colors.groupedBackground }]}
			>
				<FlatList
					contentContainerStyle={styles.content}
					contentInsetAdjustmentBehavior="automatic"
					data={filePath ? threads : []}
					keyboardDismissMode="interactive"
					keyboardShouldPersistTaps="handled"
					keyExtractor={(thread) => thread.id}
					ListEmptyComponent={
						<EmptyState
							description="Threads start on a computer: select text in the note and add a comment."
							icon={{ name: "chat", sf: "text.bubble" }}
							title="No comments yet"
						/>
					}
					renderItem={({ item }) =>
						filePath ? (
							<ThreadCard
								filePath={filePath}
								onSelect={() => setSelectedId(item.id)}
								selected={item.id === selected?.id}
								thread={item}
							/>
						) : null
					}
				/>
				{filePath && selected ? (
					<Composer filePath={filePath} key={selected.id} thread={selected} />
				) : null}
			</KeyboardAvoidingView>
		</>
	)
}

const styles = StyleSheet.create({
	author: {
		fontWeight: "600",
	},
	body: {
		fontSize: 15,
		lineHeight: 20,
	},
	card: {
		borderCurve: "continuous",
		borderRadius: IS_IOS ? 26 : 20,
		borderWidth: 2,
		gap: 12,
		marginHorizontal: 16,
		padding: 16,
	},
	cardHeader: {
		alignItems: "flex-start",
		flexDirection: "row",
		gap: 12,
	},
	composer: {
		borderTopWidth: StyleSheet.hairlineWidth,
		gap: 8,
		paddingHorizontal: 16,
		paddingTop: 8,
	},
	composerRow: {
		alignItems: "flex-end",
		flexDirection: "row",
		gap: 8,
	},
	content: {
		gap: 12,
		paddingBottom: 24,
		paddingTop: 8,
	},
	input: {
		borderRadius: 20,
		flex: 1,
		fontSize: 16,
		lineHeight: 20,
		maxHeight: 120,
		minHeight: 40,
		paddingHorizontal: 14,
		paddingVertical: 10,
	},
	mention: {
		fontWeight: "600",
	},
	mentionName: {
		flex: 1,
		fontSize: 15,
		lineHeight: 20,
	},
	mentionRow: {
		alignItems: "center",
		flexDirection: "row",
		gap: 10,
		minHeight: 44,
		paddingHorizontal: 14,
	},
	mentions: {
		borderCurve: "continuous",
		borderRadius: 16,
		borderWidth: StyleSheet.hairlineWidth,
		overflow: "hidden",
		paddingVertical: 4,
	},
	message: {
		flexDirection: "row",
		gap: 10,
	},
	messageBody: {
		flex: 1,
		gap: 2,
		minWidth: 0,
	},
	meta: {
		fontSize: 13,
		lineHeight: 18,
	},
	quote: {
		borderLeftWidth: 3,
		flex: 1,
		paddingLeft: 10,
	},
	quoteText: {
		fontSize: 14,
		lineHeight: 20,
	},
	root: {
		flex: 1,
	},
})
