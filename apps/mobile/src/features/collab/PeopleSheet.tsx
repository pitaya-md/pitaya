import { Stack } from "expo-router"
import { useState } from "react"
import { Alert, Platform } from "react-native"

import { FormRow, FormSection, FormToggle, NativeForm } from "@/components/ui/Form"
import { HeaderIconButton } from "@/components/ui/HeaderIconButton"
import {
	cancelInvite,
	copyNoteLink,
	inviteToVault,
	listNotePeople,
	setLinkSharing,
	toggleFollow,
	updateNotePage,
	useCollabNoteSession,
	useLinkSharing,
	usePendingInvites,
} from "@/features/collab/collabAdapter"
import type { CollabRole } from "@/features/collab/collabTypes"
import { toast } from "@/features/feedback/useToast"
import { dismissSheet, openSettings } from "@/features/navigation/routes"
import { useSheetFilePath } from "@/features/note/noteSheetParams"
import { FormMenu, FormTextField } from "@/features/sync/FormControls"
import { triggerSelectionHaptic } from "@/utils/haptics"

const IS_IOS = Platform.OS === "ios"
const EMAIL_PATTERN = /^[^\s@]+@[^\s@]+\.[^\s@]+$/
const INVITE_ROLES: CollabRole[] = ["Editor", "Viewer", "Guest"]

function confirmCancelInvite(id: string, email: string) {
	Alert.alert(`Cancel the invite for ${email}?`, undefined, [
		{ style: "cancel", text: "Keep" },
		{ onPress: () => cancelInvite(id), style: "destructive", text: "Cancel invite" },
	])
}

const PAGE_UPDATE_TITLES = {
	done: "Page updated",
	idle: "Update page",
	running: "Updating page…",
}

const PAGE_FOOTER =
	"Edits from this phone reach the page when you update it, or with the next edit from a computer."

export function PeopleSheet() {
	const filePath = useSheetFilePath()
	const session = useCollabNoteSession(filePath)
	const pendingInvites = usePendingInvites()
	const linkSharing = useLinkSharing(filePath)
	const [email, setEmail] = useState("")
	const [fieldKey, setFieldKey] = useState(0)
	const [pageUpdate, setPageUpdate] = useState<keyof typeof PAGE_UPDATE_TITLES>("idle")
	const [role, setRole] = useState<CollabRole>("Editor")
	const emailValid = EMAIL_PATTERN.test(email.trim())
	const editing = session.presence.filter((entry) => !entry.person.isYou)
	const people = listNotePeople()

	const invite = () => {
		if (!emailValid) return
		triggerSelectionHaptic()
		const value = email.trim()
		setEmail("")
		setFieldKey((key) => key + 1)
		void inviteToVault(value, role, filePath).then((invited) => {
			if (invited) toast(`Invited ${value}`)
		})
	}

	const copyLink = () => {
		if (!filePath) return
		void copyNoteLink(filePath).then((copied) => {
			if (copied) toast("Link copied")
		})
	}

	const updatePage = () => {
		if (!filePath) return
		setPageUpdate("running")
		void updateNotePage(filePath).then((updated) => {
			setPageUpdate(updated ? "done" : "idle")
		})
	}

	return (
		<>
			<Stack.Screen
				options={{
					title: "Share",
					headerRight: IS_IOS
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
			<NativeForm>
				<FormSection footer="Editors can change notes. Viewers can read and search." title="Invite">
					<FormTextField
						key={fieldKey}
						keyboard="email"
						onChangeText={setEmail}
						onSubmit={invite}
						placeholder="name@example.com"
					/>
					<FormRow
						title="Role"
						trailing={
							<FormMenu
								accessibilityLabel="Invite role"
								groups={[
									INVITE_ROLES.map((option) => ({
										checked: option === role,
										key: option,
										label: option === "Guest" ? "Guest (this note only)" : option,
										onPress: () => setRole(option),
									})),
								]}
								label={role}
							/>
						}
					/>
					<FormRow disabled={!emailValid} onPress={invite} tint title="Send invite" />
				</FormSection>
				{editing.length > 0 ? (
					<FormSection title="Editing now">
						{editing.map(({ person, section }) => (
							<FormRow
								icon={{ name: "circle-user", sf: "person.crop.circle" }}
								key={person.id}
								onPress={() => toggleFollow(person.id)}
								subtitle={section}
								title={person.name}
								tint={session.followingId === person.id}
								value={session.followingId === person.id ? "Following" : "Follow"}
							/>
						))}
					</FormSection>
				) : null}
				<FormSection title="People with access">
					{people.map((person) => (
						<FormRow
							icon={{ name: "circle-user", sf: "person.crop.circle" }}
							key={person.id}
							subtitle={person.isYou ? "You" : undefined}
							title={person.name}
							value={person.role}
						/>
					))}
					{pendingInvites.map((pending) => (
						<FormRow
							icon={{ name: "mail", sf: "envelope" }}
							key={pending.id}
							onPress={() => confirmCancelInvite(pending.id, pending.email)}
							subtitle={pending.expiresLabel}
							title={pending.email}
							value="Pending"
						/>
					))}
					<FormRow
						chevron
						onPress={() => {
							dismissSheet()
							openSettings("sync/members")
						}}
						title="Manage members"
					/>
				</FormSection>
				<FormSection footer={linkSharing ? PAGE_FOOTER : undefined} title="Link">
					<FormToggle
						disabled={!filePath}
						onValueChange={(value) => {
							setPageUpdate("idle")
							if (filePath) void setLinkSharing(filePath, value)
						}}
						subtitle="Anyone with the link can read this note"
						title="Share with link"
						value={linkSharing}
					/>
					{linkSharing ? (
						<FormRow icon={{ name: "link", sf: "link" }} onPress={copyLink} tint title="Copy link" />
					) : null}
					{linkSharing ? (
						<FormRow
							disabled={pageUpdate === "running"}
							icon={{ name: "reload", sf: "arrow.clockwise" }}
							onPress={updatePage}
							tint
							title={PAGE_UPDATE_TITLES[pageUpdate]}
						/>
					) : null}
				</FormSection>
			</NativeForm>
		</>
	)
}
