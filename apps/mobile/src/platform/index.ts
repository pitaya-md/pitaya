import type { Account } from "@/platform/interfaces/Account"
import type { App } from "@/platform/interfaces/App"
import type { Clipboard } from "@/platform/interfaces/Clipboard"
import type { Device } from "@/platform/interfaces/Device"
import type { Devices } from "@/platform/interfaces/Devices"
import type { Dialog } from "@/platform/interfaces/Dialog"
import type { FileSystem } from "@/platform/interfaces/FileSystem"
import type { Members } from "@/platform/interfaces/Members"
import type { NoteIndex } from "@/platform/interfaces/NoteIndex"
import type { NoteStamps } from "@/platform/interfaces/NoteStamps"
import type { Notifications } from "@/platform/interfaces/Notifications"
import type { Shares } from "@/platform/interfaces/Shares"
import type { Storage } from "@/platform/interfaces/Storage"
import type { Sync } from "@/platform/interfaces/Sync"
import type { Vault } from "@/platform/interfaces/Vault"

export type {
	Account,
	CurrentUser,
} from "@/platform/interfaces/Account"
export type { App } from "@/platform/interfaces/App"
export type { Clipboard } from "@/platform/interfaces/Clipboard"
export type { Device } from "@/platform/interfaces/Device"
export type { AccountDevice, Devices } from "@/platform/interfaces/Devices"
export type {
	AlertDialogOptions,
	ConfirmDialogOptions,
	Dialog,
	DialogFilter,
	DialogKind,
	FileDialogOptions,
	FolderDialogOptions,
} from "@/platform/interfaces/Dialog"
export type {
	FileEntry,
	FileMetadata,
	FileSnapshot,
	FileSystem,
	WatchEvent,
	WatchOptions,
} from "@/platform/interfaces/FileSystem"
export type {
	EffectiveAccess,
	EffectiveAccessLevel,
	EffectiveAccessRule,
	GivenRole,
	InvitePreview,
	Members,
	VaultGroup,
	VaultInvite,
	VaultMember,
	VaultPeople,
	VaultPresence,
} from "@/platform/interfaces/Members"
export type {
	Backlink,
	NoteIndex,
	PropertyUse,
	TaggedNote,
	VaultTag,
} from "@/platform/interfaces/NoteIndex"
export type { NoteStamps, NoteWrite } from "@/platform/interfaces/NoteStamps"
export type {
	NativeNotificationAction,
	NativeNotificationCapabilities,
	NativeNotificationFailureReason,
	NativeNotificationIcon,
	NativeNotificationKind,
	NativeNotificationPermissionState,
	NativeNotificationRequest,
	NativeNotificationResult,
	NativeNotificationSound,
	NativeNotificationSource,
	NativeNotificationUrgency,
	NotificationActivation,
	NotificationPayload,
	Notifications,
	ScheduledNotificationRequest,
} from "@/platform/interfaces/Notifications"
export type { SyncConfig } from "@/platform/interfaces/RemoteVault"
export type {
	NoteShareInfo,
	SharedNoteAttachment,
	SharedNoteBundle,
	Shares,
} from "@/platform/interfaces/Shares"
export type { Storage } from "@/platform/interfaces/Storage"
export type {
	ConflictResolution,
	ConflictTexts,
	DeletedFileInfo,
	NoteSyncMetadata,
	Sync,
	SyncActivity,
	SyncActivityKind,
	SyncEngineState,
	SyncPreferences,
	SyncProblem,
	SyncStatus,
	VersionInfo,
} from "@/platform/interfaces/Sync"
export type {
	Vault,
	VaultMetadata,
	VaultRegistryEntry,
	VaultRegistryPatch,
} from "@/platform/interfaces/Vault"

export interface Platform {
	fs: FileSystem
	dialog: Dialog
	clipboard: Clipboard
	storage: Storage
	vault: Vault
	app: App
	device: Device
	account: Account
	sync: Sync
	members: Members
	shares: Shares
	devices: Devices
	noteIndex: NoteIndex
	noteStamps: NoteStamps
	notifications: Notifications
}

let _platform: Platform | null = null

export function initPlatform(platform: Platform): void {
	_platform = platform
}

export function getPlatform(): Platform {
	if (!_platform) {
		throw new Error("Platform not initialized. Call initPlatform() first.")
	}
	return _platform
}
