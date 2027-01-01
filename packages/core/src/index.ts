export {
	compareFileEntryNames,
	ensureMarkdownExtension,
	type FileFingerprint,
	getBaseName,
	getExtension,
	getNoteTitle,
	getParentPath,
	getRelativePath,
	getVaultFilePath,
	isImagePath,
	isMarkdownPath,
	isPathOrDescendant,
	isPdfPath,
	joinPath,
	mapWithConcurrency,
	normalizePath,
	replacePathPrefix,
	splitExtension,
	stripMarkdownExtension,
	toVaultRelativePath,
	VAULT_CONFIG_DIR,
	VAULT_FILES,
} from "@pitaya/platform/utils"
export {
	type CollabNoteBinding,
	type CollabNoteState,
	getCollabNoteState,
	retainCollabNote,
	subscribeCollabNotes,
} from "./collab/collabRuntime"
export { useCollabNote, useCollabNoteState } from "./collab/useCollabNote"
export {
	type InviteDeepLink,
	parseInviteDeepLink,
} from "./deepLinks/inviteDeepLink"
export { parseSharedNoteDeepLink, type SharedNoteDeepLink } from "./deepLinks/sharedNoteDeepLink"
export { parseTemplateDeepLink } from "./deepLinks/templateDeepLink"
export { type NoteIndexState, useNoteIndexStore } from "./indexing/noteIndex"
export {
	type ExternalChangeEvent,
	type LiveDocumentHandler,
	type LiveWriteOptions,
	type NoteCacheEntry,
	noteCache,
	type Snapshot,
	type SnapshotTrigger,
} from "./noteCache"
export { mutateNote } from "./notes/mutateNote"
export { extractHeadings, type NoteHeading } from "./notes/outline"
export {
	createCoreServices,
	getWorkspaceOpenTabOptions,
	openPluginMarkdownTab,
	PLUGIN_MARKDOWN_NOTE_VIEW_ID,
} from "./pluginHostServices"
export {
	createVaultFolder,
	getDefaultVaultLocation,
	linkVaultFolder,
	loadVaultListItems,
	type RegisterVaultFolderOptions,
	registerVaultFolder,
	resolveVaultColor,
	resolveVaultListStatus,
	unlinkVaultFolder,
	VAULT_COLORS,
	type VaultListItem,
	type VaultListStatus,
} from "./runtime/addVault"
export {
	type AppRuntimeOptions,
	canStartSync,
	type SyncStartInput,
	startAppRuntime,
	startSyncLifecycle,
} from "./runtime/appRuntime"
export {
	bootstrapApp,
	flushPendingWrites,
	openLastVault,
} from "./runtime/appStartup"
export {
	confirmDeleteEntry,
	createFileCommandEntries,
	createNote,
	FILE_COMMAND_IDS,
	type FileCommandHost,
	type FileEntryAction,
	type FileEntryActionId,
	type FileEntryActionTarget,
	getFileEntryActions,
} from "./runtime/fileActions"
export {
	type NoteDocumentSession,
	type NoteDocumentSessionOptions,
	type NoteDocumentSnapshot,
	openNoteDocumentSession,
} from "./runtime/noteDocumentSession"
export {
	deleteImpact,
	forgetImpact,
	type ImpactCell,
	type ImpactTone,
	leaveImpact,
	unlinkImpact,
	type VaultImpact,
} from "./runtime/vaultImpacts"
export {
	type CreateVaultFromFolderOptions,
	consumePendingOnboardingNote,
	createVaultFromFolder,
	DEFAULT_VAULT_NAME,
	getDefaultVaultName,
	getRegistryOpenOptions,
	openVaultSession,
	type PickedFolder,
	resolvePickedFolder,
} from "./runtime/vaultSession"
export {
	type AccessState,
	assertVaultPathWritable,
	canReadVaultPath,
	canWriteVaultPath,
	useAccessStore,
} from "./stores/accessStore"
export { type AppState, useAppStore } from "./stores/appStore"
export { type AuthState, useAuthStore } from "./stores/authStore"
export { type DevicesState, useDevicesStore } from "./stores/devicesStore"
export {
	type CursorPosition,
	type DocumentOverview,
	type EditorMode,
	type EditorState,
	useEditorStore,
} from "./stores/editorStore"
export { type MembersState, useMembersStore } from "./stores/membersStore"
export { type NoteSharesState, useNoteSharesStore } from "./stores/noteSharesStore"
export {
	createDefaultSyncConfig,
	normalizeSyncConfig,
	type RemoteVaultState,
	useRemoteVaultStore,
} from "./stores/remoteVaultStore"
export {
	type SyncLogEntry,
	type SyncLogLevel,
	type SyncLogState,
	useSyncLogStore,
} from "./stores/syncLogStore"
export {
	createDefaultSyncPreferences,
	isSyncImagePath,
	normalizeSyncPathPattern,
	normalizeSyncPreferences,
	type SyncState,
	shouldIgnoreSyncPath,
	useSyncStore,
} from "./stores/syncStore"
export { selectUsedTags, type TagsState, useTagsStore } from "./stores/tagsStore"
export {
	clampLeftSidebarWidth,
	LEFT_SIDEBAR_WIDTH_BOUNDS,
	type LeftSidebarLayout,
	type LeftSidebarView,
	type RightSidebarLayout,
	type RightSidebarPanel,
	type UIState,
	useUIStore,
} from "./stores/uiStore"
export {
	getVaultIndex,
	type OpenVaultOptions,
	setDatabaseViewNotes,
	subscribeRenames,
	subscribeVaultIndexChanges,
	trackCreatedFiles,
	useVaultStore,
	type VaultFileChange,
	type VaultMetadata,
	type VaultRegistryEntry,
	type VaultState,
} from "./stores/vaultStore"
export {
	type FileTabKind,
	getRecentFilePaths,
	inferFileTabKind,
	type LeafNode,
	type OpenTabOptions,
	type Pane,
	type SplitDirection,
	type SplitNode,
	type SplitTree,
	type Tab,
	type TabType,
	useWorkspaceStore,
	type ViewTabState,
	type WorkspaceState,
} from "./stores/workspaceStore"
export {
	type AccessEvaluator,
	createAccessEvaluator,
	normalizeAccessPath,
} from "./sync/access"
export { changesFileHere } from "./sync/activity"
export {
	buildSyncLogItems,
	describeSyncLogEntry,
	formatSyncLogPaths,
	groupSyncLogItems,
	type SyncLogGroup,
	type SyncLogItem,
	type SyncLogKind,
	type SyncLogPresentation,
	type SyncLogTone,
} from "./sync/logPresentation"
export { type CoreNotification, sendCoreNotification } from "./sync/nativeNotifications"
export {
	ATTACHMENT_BUDGET_BYTES,
	buildSharedNoteBundle,
	isExternalSource as isSharedNoteExternalSource,
	readImage as readSharedNoteImage,
	type SharedNoteBundleDeps,
	toBase64 as sharedNoteBytesToBase64,
} from "./sync/noteShareBundle"
export {
	formatLastSyncedAt,
	resolveSyncIndicatorStatus,
	SYNC_STATUS_PRESENTATION,
	type SyncIndicatorInput,
	type SyncIndicatorKind,
	type SyncIndicatorStatus,
	type SyncStatusPresentation,
	type SyncStatusTone,
} from "./sync/presentation"
export {
	BILLING_URL,
	CLOUD_SERVER_LABEL,
	DEFAULT_CLOUD_SYNC_SERVER_URL,
	DEFAULT_SELF_HOSTED_SYNC_SERVER_URL,
	DEFAULT_SYNC_SERVER_URL,
	describeServerUrl,
	getSyncServerLabel,
	normalizeServerUrl,
	resolveSyncServerUrl,
	syncServerConfig,
} from "./sync/serverConfig"
export { inlineAttachments, rewriteAttachmentLinks } from "./sync/sharedNote"
export {
	fromBase64 as sharedNoteBase64ToBytes,
	saveSharedNoteCopy,
} from "./sync/sharedNoteCopy"
export { startNativeNotifications } from "./sync/syncNotifications"
export {
	type EntryNameKind,
	getEditableEntryName,
	getEntryNameKind,
	getNotePathPresentation,
	getNoteTitleError,
	getPortableFileNameError,
	type NamedEntry,
	type NotePathPresentation,
	type NotePathSegment,
	toEntryFileName,
	validateEntryName,
} from "./utils/fileName"
export {
	buildFileTree,
	canMoveEntryTo,
	type FileTreeCreateRow,
	type FileTreeNode,
	type FileTreeNodeRow,
	type FileTreeOptions,
	type FileTreeRow,
	type FileTreeVisibleNodeRow,
	getFileTreeNodeTitle,
	getMoveDestinations,
	type MovableEntry,
	type MoveDestination,
	projectVisibleFileTree,
	type VisibleFileTreeProjection,
} from "./utils/fileTree"
export { type FolderNoteCount, getFolderNoteCounts } from "./utils/folders"
export {
	createDefaultFrontmatter,
	extractAllTags,
	extractInlineTags,
	type Frontmatter,
	hasFrontmatter,
	type ParsedNote,
	parseNoteFrontmatter,
	renameTagInContent,
} from "./utils/frontmatter"
export {
	canStepNavigationHistory,
	EMPTY_NAVIGATION_HISTORY,
	isSameNavigationLocation,
	type NavigationDirection,
	type NavigationHistory,
	type NavigationLocation,
	pushNavigationLocation,
	stepNavigationHistory,
} from "./utils/navigationHistory"
export { oneAtATime } from "./utils/oneAtATime"
export { type AppOperationError, getErrorMessage, reportAppError } from "./utils/reportAppError"
export { fileEntryMtimeToMs, formatRelativeTime, type RelativeTimeStyle } from "./utils/time"
export {
	isEmptyVaultIndexDelta,
	isStructuralVaultIndexDelta,
	VaultIndex,
	type VaultIndexChange,
	type VaultIndexDelta,
} from "./vault/vaultIndex"
export { useFolderEntries, useVaultModifiedTimes } from "./vault/vaultIndexHooks"
