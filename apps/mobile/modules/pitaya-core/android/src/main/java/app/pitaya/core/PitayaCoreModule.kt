package app.pitaya.core

import app.pitaya.core.rust.Account
import app.pitaya.core.rust.AccountDevice
import app.pitaya.core.rust.Backlink
import app.pitaya.core.rust.BlockedItem
import app.pitaya.core.rust.ChangeReason
import app.pitaya.core.rust.ConflictTexts
import app.pitaya.core.rust.CoreException
import app.pitaya.core.rust.DeletedFile
import app.pitaya.core.rust.FileOrigin
import app.pitaya.core.rust.FoundNote
import app.pitaya.core.rust.ImportProgress
import app.pitaya.core.rust.InstalledItem
import app.pitaya.core.rust.InvitePreview
import app.pitaya.core.rust.InviteRole
import app.pitaya.core.rust.ItemGroup
import app.pitaya.core.rust.ItemKind
import app.pitaya.core.rust.ItemListing
import app.pitaya.core.rust.ItemOrder
import app.pitaya.core.rust.KeptSide
import app.pitaya.core.rust.KeptVersion
import app.pitaya.core.rust.LinkEnd
import app.pitaya.core.rust.Marketplace
import app.pitaya.core.rust.MarketplaceItem
import app.pitaya.core.rust.MemberGroup
import app.pitaya.core.rust.NewTemplate
import app.pitaya.core.rust.NotePresence
import app.pitaya.core.rust.NoteSuggestion
import app.pitaya.core.rust.NoteSummary
import app.pitaya.core.rust.NoteWrite
import app.pitaya.core.rust.OpenVault
import app.pitaya.core.rust.OpenedTemplate
import app.pitaya.core.rust.PassagePart
import app.pitaya.core.rust.PendingInvite
import app.pitaya.core.rust.PluginListener
import app.pitaya.core.rust.PropertyUse
import app.pitaya.core.rust.Protection
import app.pitaya.core.rust.PublicNote
import app.pitaya.core.rust.PublicTemplate
import app.pitaya.core.rust.Server
import app.pitaya.core.rust.ServerVault
import app.pitaya.core.rust.SharedTemplate
import app.pitaya.core.rust.SuggestionChoice
import app.pitaya.core.rust.SyncListener
import app.pitaya.core.rust.SyncedVersion
import app.pitaya.core.rust.TaggedNote
import app.pitaya.core.rust.TemplateAudience
import app.pitaya.core.rust.TemplateKind
import app.pitaya.core.rust.TextFile
import app.pitaya.core.rust.ThemeManifest
import app.pitaya.core.rust.TypedStart
import app.pitaya.core.rust.VaultEntry
import app.pitaya.core.rust.VaultIdentity
import app.pitaya.core.rust.VaultMember
import app.pitaya.core.rust.VaultPeople
import app.pitaya.core.rust.VaultTag
import app.pitaya.core.rust.addTask
import app.pitaya.core.rust.answerReminder
import app.pitaya.core.rust.builtinThemes
import app.pitaya.core.rust.changeDatabase
import app.pitaya.core.rust.changeDeviceSettings
import app.pitaya.core.rust.changeTask
import app.pitaya.core.rust.changedWords
import app.pitaya.core.rust.communityThemes
import app.pitaya.core.rust.databasePresets
import app.pitaya.core.rust.defaultSettings
import app.pitaya.core.rust.deviceSettings
import app.pitaya.core.rust.findEmoji
import app.pitaya.core.rust.inspectImportFile
import app.pitaya.core.rust.inspectImportFolder
import app.pitaya.core.rust.isDatabaseText
import app.pitaya.core.rust.joinTypedText
import app.pitaya.core.rust.permissionWords
import app.pitaya.core.rust.portableName
import app.pitaya.core.rust.previewImportFile
import app.pitaya.core.rust.readDatabasePreset
import app.pitaya.core.rust.readSharedPreset
import app.pitaya.core.rust.readTaskForm
import app.pitaya.core.rust.readTeamTemplate
import app.pitaya.core.rust.readThemeManifest
import app.pitaya.core.rust.recentNotes
import app.pitaya.core.rust.reminderActions
import app.pitaya.core.rust.sharePreset
import app.pitaya.core.rust.tagPalette
import app.pitaya.core.rust.templatePage
import app.pitaya.core.rust.textChanges
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.exception.Exceptions
import expo.modules.kotlin.functions.Coroutine
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.modules.ModuleDefinitionBuilder
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class PitayaCoreModule : Module() {
  private val servers by lazy {
    Servers(appContext.reactContext?.applicationContext ?: throw Exceptions.ReactContextLost())
  }

  internal val openVaults by lazy {
    val context = appContext.reactContext ?: throw Exceptions.ReactContextLost()
    OpenVaults(File(context.filesDir, "Pitaya/state.json").path)
  }

  @Volatile private var importing: ImportProgress? = null

  /** Keeps its lists next to the other files of the app. */
  private val marketplace by lazy {
    val context = appContext.reactContext ?: throw Exceptions.ReactContextLost()
    Certificates.prepare(context.applicationContext)
    Marketplace(File(context.filesDir, "marketplace").path)
  }

  override fun definition() = ModuleDefinition {
    Name("PitayaCore")

    Events("sync", "plugins")

    files()
    searches()
    databases()
    versionsAndSync()
    accounts()
    themesAndMarketplace()
    plugins()
  }

  /* A method of Java holds at most 64 KB, so the calls are in parts. */

  private fun ModuleDefinitionBuilder.files() {
    AsyncFunction("recentNotes") Coroutine { vault: String, limit: Int ->
      core { recentNotes(vault, limit.toUInt()).map { it.fields() } }
    }

    AsyncFunction("vaultIdentity") Coroutine { vault: String ->
      within(vault) { it.identity().fields() }
    }

    AsyncFunction("setVaultName") Coroutine { vault: String, name: String? ->
      within(vault) { it.setName(name) }
    }

    AsyncFunction("vaultEntries") Coroutine { vault: String ->
      within(vault) { open -> open.entries().map { it.fields() } }
    }

    AsyncFunction("listFolder") Coroutine { vault: String, folder: String ->
      within(vault) { open -> open.list(folder).map { it.fields() } }
    }

    AsyncFunction("statEntry") Coroutine { vault: String, path: String ->
      within(vault) { it.stat(path).fields() }
    }

    AsyncFunction("readText") Coroutine { vault: String, path: String ->
      within(vault) { it.readText(path).fields() }
    }

    AsyncFunction("readTexts") Coroutine { vault: String, paths: List<String> ->
      within(vault) { open -> open.readTexts(paths).map { it?.fields() } }
    }

    AsyncFunction("readBytes") Coroutine { vault: String, path: String ->
      within(vault) { it.readBytes(path) }
    }

    AsyncFunction("writeText") Coroutine
      { vault: String, path: String, text: String, isTyping: Boolean ->
        within(vault) { it.writeText(path, text, isTyping).fields() }
      }

    AsyncFunction("editText") Coroutine
      { vault: String, path: String, base: String, text: String ->
        within(vault) { it.editText(path, base, text) }
      }

    AsyncFunction("writeBytes") Coroutine { vault: String, path: String, bytes: ByteArray ->
      within(vault) { it.writeBytes(path, bytes) }
    }

    AsyncFunction("createFolder") Coroutine { vault: String, path: String ->
      within(vault) { it.createFolder(path) }
    }

    AsyncFunction("renameEntry") Coroutine { vault: String, from: String, to: String ->
      within(vault) { it.rename(from, to) }
    }

    AsyncFunction("deleteEntry") Coroutine { vault: String, path: String ->
      within(vault) { it.delete(path) }
    }
  }

  private fun ModuleDefinitionBuilder.searches() {
    AsyncFunction("searchNotes") Coroutine { vault: String, query: String, limit: Int ->
      within(vault) { open -> open.search(query, limit.toUInt()).map { it.fields() } }
    }

    AsyncFunction("searchNoteNames") Coroutine { vault: String, query: String, limit: Int ->
      within(vault) { open -> open.searchNames(query, limit.toUInt()).map { it.fields() } }
    }

    AsyncFunction("unlinkedMentions") Coroutine
      { vault: String, note: String, linked: List<String>, limit: Int ->
        within(vault) { open ->
          open.unlinkedMentions(note, linked, limit.toUInt()).map { it.fields() }
        }
      }

    AsyncFunction("vaultTags") Coroutine { vault: String ->
      within(vault) { open -> open.tags().map { it.fields() } }
    }

    AsyncFunction("taggedNotes") Coroutine { vault: String, tag: String ->
      within(vault) { open -> open.taggedNotes(tag).map { it.fields() } }
    }

    AsyncFunction("backlinks") Coroutine { vault: String, note: String ->
      within(vault) { open -> open.backlinks(note).map { it.fields() } }
    }

    AsyncFunction("followLink") Coroutine { vault: String, note: String, target: String, isWiki: Boolean ->
      within(vault) { it.followLink(note, target, isWiki).fields() }
    }

    AsyncFunction("findPicture") Coroutine { vault: String, note: String, destination: String ->
      within(vault) { it.findPicture(note, destination) }
    }

    AsyncFunction("suggest") Coroutine { vault: String, note: String, kind: String, query: String ->
      within(vault) { open -> open.suggest(note, typedStart(kind, query)).map { it.fields() } }
    }

    AsyncFunction("taskLists") Coroutine { vault: String, today: String ->
      within(vault) { it.taskLists(today) }
    }

    AsyncFunction("planReminders") Coroutine { vault: String, now: String, settings: String ->
      within(vault) { it.planReminders(now, settings) }
    }
  }

  private fun ModuleDefinitionBuilder.databases() {
    AsyncFunction("databases") Coroutine { vault: String ->
      within(vault) { it.databases() }
    }

    AsyncFunction("plainFolders") Coroutine { vault: String, most: Int ->
      within(vault) { it.plainFolders(most.toUInt()) }
    }

    AsyncFunction("galleryPictures") Coroutine {
      vault: String, notes: List<String>, property: String? ->
      within(vault) { it.galleryPictures(notes, property) }
    }

    AsyncFunction("databasePage") Coroutine {
      vault: String, folder: String, view: String?, search: String, reader: String ->
      within(vault) { it.databasePage(folder, view, search, reader) }
    }

    AsyncFunction("addDatabaseRow") Coroutine {
      vault: String, folder: String, view: String, group: String?, template: String?, reader: String ->
      within(vault) { it.addDatabaseRow(folder, view, group, template, reader) }
    }

    AsyncFunction("createDatabase") Coroutine {
      vault: String, parent: String, name: String, preset: String, hasSamples: Boolean ->
      within(vault) { it.createDatabase(parent, name, preset, hasSamples) }
    }

    AsyncFunction("detachedDatabase") Coroutine { vault: String, folder: String ->
      within(vault) { it.detachedDatabase(folder) }
    }

    AsyncFunction("rowTemplate") Coroutine { vault: String, note: String ->
      within(vault) { it.rowTemplate(note) }
    }

    AsyncFunction("databasePreset") Coroutine {
      vault: String, folder: String, hint: String?, hasTemplates: Boolean, hasExamples: Boolean ->
      within(vault) { it.databasePreset(folder, hint, hasTemplates, hasExamples) }
    }

    AsyncFunction("sharedProperties") Coroutine { vault: String, note: String ->
      within(vault) { it.sharedProperties(note) }
    }

    AsyncFunction("noteProperties") Coroutine {
      vault: String, note: String, text: String, context: String ->
      within(vault) { it.noteProperties(note, text, context) }
    }

    AsyncFunction("editProperty") Coroutine {
      vault: String, text: String, key: String, edit: String ->
      within(vault) { it.editProperty(text, key, edit) }
    }

    AsyncFunction("stampNote") Coroutine {
      vault: String, text: String, write: String, author: String? ->
      within(vault) { it.stampNote(text, NoteWrite.valueOf(write.uppercase()), author) }
    }

    AsyncFunction("tagColors") Coroutine { vault: String -> within(vault) { it.tagColors() } }

    AsyncFunction("changeTagColors") Coroutine {
      vault: String, cleared: List<String>, chosen: Map<String, String> ->
      within(vault) { it.changeTagColors(cleared, chosen) }
    }

    AsyncFunction("defineProperty") Coroutine { vault: String, name: String, kind: String ->
      within(vault) { it.defineProperty(name, kind) }
    }

    AsyncFunction("changeProperty") Coroutine {
      vault: String, key: String, kind: String, change: String ->
      within(vault) { it.changeProperty(key, kind, change) }
    }

    AsyncFunction("templates") Coroutine { vault: String, team: String, timeZone: String ->
      within(vault) { it.templates(team, timeZone) }
    }

    AsyncFunction("createTemplate") Coroutine { vault: String, draft: String ->
      within(vault) { it.createTemplate(draft) }
    }

    AsyncFunction("placeTemplate") Coroutine { vault: String, id: String, folder: String, file: String ->
      within(vault) { it.placeTemplate(id, folder, file) }
    }

    AsyncFunction("deleteTemplate") Coroutine { vault: String, id: String ->
      within(vault) { it.deleteTemplate(id) }
    }

    AsyncFunction("templatePlace") Coroutine { vault: String, template: String, title: String, timeZone: String ->
      within(vault) { it.templatePlace(template, title, timeZone) }
    }

    AsyncFunction("previewTemplate") Coroutine { vault: String, source: String, request: String, timeZone: String ->
      within(vault) { it.previewTemplate(source, request, timeZone) }
    }

    AsyncFunction("noteFromTemplate") Coroutine { vault: String, source: String, request: String, timeZone: String ->
      within(vault) { it.noteFromTemplate(source, request, timeZone) }
    }

    AsyncFunction("dailyNotePath") Coroutine { vault: String, settings: String, timeZone: String ->
      within(vault) { it.dailyNotePath(settings, timeZone) }
    }

    AsyncFunction("openDailyNote") Coroutine { vault: String, settings: String, timeZone: String ->
      within(vault) { it.openDailyNote(settings, timeZone) }
    }

    AsyncFunction("rememberSharedDatabase") Coroutine { vault: String, folder: String, share: String ->
      within(vault) { it.rememberSharedDatabase(folder, share) }
    }

    AsyncFunction("templateExamples") Coroutine { vault: String, template: String, title: String, timeZone: String ->
      within(vault) { it.templateExamples(template, title, timeZone) }
    }

    AsyncFunction("addPublicTemplate") Coroutine {
      vault: String, bundle: String, slug: String, version: Int ->
      within(vault) { it.addPublicTemplate(bundle, slug, version.toUInt()) }
    }

    AsyncFunction("insertTemplate") Coroutine {
      vault: String, source: String, text: String, title: String, offset: Int?, timeZone: String ->
      within(vault) { it.insertTemplate(source, text, title, offset?.toUInt(), timeZone) }
    }

    AsyncFunction("bookmarks") Coroutine { vault: String -> within(vault) { it.bookmarks() } }

    AsyncFunction("setBookmark") Coroutine { vault: String, path: String, isBookmarked: Boolean ->
      within(vault) { it.setBookmark(path, isBookmarked) }
    }

    AsyncFunction("moveBookmark") Coroutine { vault: String, from: String, to: String ->
      within(vault) { it.moveBookmark(from, to) }
    }

    AsyncFunction("reorderBookmark") Coroutine { vault: String, path: String, index: Int ->
      within(vault) { it.reorderBookmark(path, index.toUInt()) }
    }

    AsyncFunction("noteComments") Coroutine { vault: String, note: String ->
      within(vault) { it.noteComments(note) }
    }

    AsyncFunction("replyToComment") Coroutine {
      vault: String, note: String, thread: String, author: String?, text: String, people: String ->
      within(vault) { it.replyToComment(note, thread, author, text, people) }
    }

    AsyncFunction("resolveComment") Coroutine {
      vault: String, note: String, thread: String, author: String?, isResolved: Boolean ->
      within(vault) { it.resolveComment(note, thread, author, isResolved) }
    }

    AsyncFunction("commentNews") Coroutine {
      vault: String, path: String, person: String, since: Double ->
      within(vault) { it.commentNews(path, person, since.toLong()) }
    }

    AsyncFunction("noteMentions") Coroutine { vault: String, note: String, name: String ->
      within(vault) { it.noteMentions(note, name) }
    }

    AsyncFunction("settings") Coroutine { vault: String -> within(vault) { it.settings() } }

    AsyncFunction("changeSettings") Coroutine { vault: String, changes: String ->
      within(vault) { it.changeSettings(changes) }
    }

    AsyncFunction("deviceSettings") Coroutine { folder: String -> core { deviceSettings(folder) } }

    AsyncFunction("changeDeviceSettings") Coroutine { folder: String, changes: String ->
      core { changeDeviceSettings(folder, changes) }
    }

    AsyncFunction("inspectImportFolder") Coroutine { location: String ->
      core { inspectImportFolder(location) }
    }

    AsyncFunction("inspectImportFile") Coroutine { location: String ->
      core { inspectImportFile(location) }
    }

    AsyncFunction("previewImportFile") Coroutine { location: String ->
      core { previewImportFile(location) }
    }

    AsyncFunction("importFiles") Coroutine { vault: String, folder: String, files: String ->
      within(vault) { it.importFiles(folder, files) }
    }

    AsyncFunction("addFile") Coroutine {
        vault: String,
        folder: String,
        name: String,
        location: String ->
      within(vault) { it.addFile(folder, name, location) }
    }

    AsyncFunction("importObsidian") Coroutine {
        vault: String,
        location: String,
        folder: String,
        usesSettings: Boolean ->
      val progress = ImportProgress()
      importing = progress
      within(vault) { it.importObsidian(location, folder, usesSettings, progress) }
    }

    AsyncFunction("useObsidianSettings") Coroutine { vault: String ->
      within(vault) { it.useObsidianSettings() }
    }

    Function("importedFiles") { -> importing?.done()?.toInt() ?: 0 }

    Function("cancelImport") { -> importing?.cancel() }

    Function("portableName") { title: String -> portableName(title) }

    AsyncFunction("exportHtml") Coroutine { vault: String, path: String, text: String ->
      within(vault) { it.exportHtml(path, text) }
    }

    AsyncFunction("exportCsv") Coroutine { vault: String, path: String, text: String ->
      within(vault) { it.exportCsv(path, text) }
    }

    Function("defaultSettings") { -> answer { defaultSettings() } }

    Function("findEmoji") { query: String -> answer { findEmoji(query) } }

    Function("readTeamTemplate") { bundle: String, remote: String, updatedAt: String ->
      answer { readTeamTemplate(bundle, remote, updatedAt) }
    }

    Function("readSharedPreset") { bundle: String -> answer { readSharedPreset(bundle) } }

    Function("sharePreset") { preset: String -> answer { sharePreset(preset) } }

    Function("templatePage") { text: String -> answer { templatePage(text) } }

    Function("changeDatabase") { text: String, change: String -> answer { changeDatabase(text, change) } }

    Function("tagPalette") {
      tagPalette().map { mapOf("name" to it.name, "color" to it.color) }
    }

    Function("isDatabaseText") { text: String -> answer { isDatabaseText(text) } }

    Function("databasePresets") { answer { databasePresets() } }

    Function("readDatabasePreset") { text: String -> answer { readDatabasePreset(text) } }

    Function("reminderActions") { answer { reminderActions() } }

    Function("readTaskForm") {
      source: String?, text: String, answers: String, today: String, settings: String ->
      answer { readTaskForm(source, text, answers, today, settings) }
    }

    Function("changeTask") {
      text: String, line: Int, source: String, change: String, today: String, settings: String ->
      answer { changeTask(text, line.toUInt(), source, change, today, settings) }
    }

    Function("addTask") {
      inbox: String, text: String, answers: String, today: String, settings: String ->
      answer { addTask(inbox, text, answers, today, settings) }
    }

    Function("answerReminder") {
      text: String, reminder: String, action: String, now: String, settings: String ->
      answer { answerReminder(text, reminder, action, now, settings) }
    }

    AsyncFunction("propertyUses") Coroutine { vault: String, keys: List<String> ->
      within(vault) { open -> open.propertyUses(keys).map { it.fields() } }
    }
  }

  private fun ModuleDefinitionBuilder.versionsAndSync() {
    AsyncFunction("noteVersions") Coroutine { vault: String, note: String ->
      within(vault) { open -> open.versions(note).map { it.fields() } }
    }

    AsyncFunction("readNoteVersion") Coroutine { vault: String, note: String, id: String ->
      within(vault) { it.readVersion(note, id) }
    }

    AsyncFunction("keepNoteVersion") Coroutine
      { vault: String, note: String, text: String, reason: String ->
        within(vault) { it.keepVersion(note, text, ChangeReason.valueOf(reason.uppercase())) }
      }

    AsyncFunction("startSync") Coroutine
      { vault: String, server: String, id: String, oldState: String? ->
        on(server) { openVaults.at(vault).startSync(it, id, oldState, listenerOf(vault)) }
      }

    AsyncFunction("knownAccess") Coroutine { vault: String ->
      within(vault) { it.knownAccess() }
    }

    AsyncFunction("stopSync") Coroutine { vault: String, isUnlinked: Boolean ->
      within(vault) { it.stopSync(isUnlinked) }
    }

    AsyncFunction("pauseSync") Coroutine { vault: String, isPaused: Boolean ->
      within(vault) { it.pauseSync(isPaused) }
    }

    AsyncFunction("syncNow") Coroutine { vault: String ->
      within(vault) { it.syncNow() }
    }

    AsyncFunction("setUnsavedNotes") Coroutine { vault: String, notes: List<String> ->
      within(vault) { it.setUnsavedNotes(notes) }
    }

    AsyncFunction("setSyncPreferences") Coroutine { vault: String, preferences: String ->
      within(vault) { it.setSyncPreferences(preferences) }
    }

    AsyncFunction("conflictTexts") Coroutine { vault: String, note: String ->
      within(vault) { it.conflictTexts(note).fields() }
    }

    AsyncFunction("resolveConflict") Coroutine
      { vault: String, note: String, side: String, text: String? ->
        within(vault) {
          val kept = when (side) {
            "local" -> KeptSide.Local
            "remote" -> KeptSide.Remote
            else -> KeptSide.Text(text.orEmpty())
          }
          it.resolveConflict(note, kept)
        }
      }

    AsyncFunction("syncedVersions") Coroutine { vault: String, path: String ->
      within(vault) { open -> open.syncedVersions(path).map { it.fields() } }
    }

    AsyncFunction("readSyncedVersion") Coroutine { vault: String, path: String, version: Int ->
      within(vault) { it.readSyncedVersion(path, version.toUInt()) }
    }

    AsyncFunction("restoreSyncedVersion") Coroutine { vault: String, path: String, version: Int? ->
      within(vault) { it.restoreSyncedVersion(path, version?.toUInt()) }
    }

    AsyncFunction("deletedFiles") Coroutine { vault: String ->
      within(vault) { open -> open.deletedFiles().map { it.fields() } }
    }

    AsyncFunction("fileOrigin") Coroutine { vault: String, path: String ->
      within(vault) { it.fileOrigin(path)?.fields() }
    }
  }

  private fun ModuleDefinitionBuilder.accounts() {
    AsyncFunction("checkServer") Coroutine { server: String ->
      on(server) {
        it.check()
        it.address()
      }
    }

    AsyncFunction("account") Coroutine { server: String ->
      on(server) { it.account()?.fields() }
    }

    AsyncFunction("removedFrom") Coroutine { server: String ->
      on(server) { it.removedFrom() }
    }

    AsyncFunction("deletedAccount") Coroutine { server: String ->
      on(server) { it.deletedAccount() }
    }

    AsyncFunction("beginSignIn") Coroutine { server: String, registers: Boolean ->
      on(server) { it.beginSignIn(registers) }
    }

    AsyncFunction("finishSignIn") Coroutine { server: String, link: String ->
      on(server) { it.finishSignIn(link).fields() }
    }

    AsyncFunction("signOut") Coroutine { server: String, everywhere: Boolean ->
      on(server) { it.signOut(everywhere) }
    }

    AsyncFunction("accountPage") Coroutine { server: String ->
      on(server) { it.accountPage() }
    }

    AsyncFunction("unlockKeys") Coroutine { server: String, typed: String ->
      on(server) { it.unlockKeys(typed) }
    }

    AsyncFunction("vaults") Coroutine { server: String ->
      on(server) { known -> known.vaults().map { it.fields() } }
    }

    AsyncFunction("createVault") Coroutine
      { server: String, id: String, name: String, protection: String ->
        on(server) {
          val isPrivate = protection == "private"
          it.createVault(id, name, if (isPrivate) Protection.PRIVATE else Protection.STANDARD)
            .fields()
        }
      }

    AsyncFunction("deleteVault") Coroutine { server: String, id: String ->
      on(server) { it.deleteVault(id) }
    }

    AsyncFunction("vaultAccess") Coroutine { server: String, id: String ->
      on(server) { it.vaultAccess(id).inScript() }
    }

    AsyncFunction("invite") Coroutine
      { server: String, vault: String, id: String, email: String, role: String, note: String? ->
        on(server) { it.invite(vault, id, email, InviteRole.valueOf(role.uppercase()), note) }
      }

    AsyncFunction("acceptInvite") Coroutine { server: String, token: String, key: String? ->
      on(server) { it.acceptInvite(token, key).fields() }
    }

    AsyncFunction("previewInvite") Coroutine { server: String, token: String ->
      on(server) { it.previewInvite(token).fields() }
    }

    AsyncFunction("cancelInvite") Coroutine { server: String, vault: String, id: String ->
      on(server) { it.cancelInvite(vault, id) }
    }

    AsyncFunction("plan") Coroutine { server: String ->
      on(server) { it.plan()?.inScript() }
    }

    AsyncFunction("devices") Coroutine { server: String ->
      on(server) { it.devices().map { device -> device.fields() } }
    }

    AsyncFunction("vaultPeople") Coroutine { server: String, vault: String ->
      on(server) { it.vaultPeople(vault).fields() }
    }

    AsyncFunction("setMemberRole") Coroutine
      { server: String, vault: String, member: String, role: String ->
        on(server) { it.setMemberRole(vault, member, InviteRole.valueOf(role.uppercase())) }
      }

    AsyncFunction("removeMember") Coroutine { server: String, vault: String, member: String ->
      on(server) { it.removeMember(vault, member) }
    }

    AsyncFunction("createGroup") Coroutine { server: String, vault: String, name: String ->
      on(server) { it.createGroup(vault, name).fields() }
    }

    AsyncFunction("deleteGroup") Coroutine { server: String, vault: String, id: String ->
      on(server) { it.deleteGroup(vault, id) }
    }

    AsyncFunction("publicNotes") Coroutine { server: String, vault: String ->
      on(server) { known -> known.publicNotes(vault).map { it.fields() } }
    }

    AsyncFunction("publishNote") Coroutine
      { server: String, vault: String, path: String, page: String ->
        on(server) { it.publishNote(vault, path, page).fields() }
      }

    AsyncFunction("publishNoteAgain") Coroutine
      { server: String, vault: String, id: String, path: String, link: String?, page: String ->
        on(server) { it.publishNoteAgain(vault, PublicNote(id, path, link), page).fields() }
      }

    AsyncFunction("stopPublishing") Coroutine { server: String, vault: String, id: String ->
      on(server) { it.stopPublishing(vault, id) }
    }

    AsyncFunction("sharedPage") Coroutine { server: String, id: String, key: String ->
      on(server) { it.sharedPage(id, key) }
    }

    AsyncFunction("teamTemplates") Coroutine { server: String, vault: String ->
      on(server) { known -> known.teamTemplates(vault).map { it.fields() } }
    }

    AsyncFunction("teamTemplateContent") Coroutine { server: String, vault: String, id: String ->
      on(server) { it.teamTemplateContent(vault, id) }
    }

    AsyncFunction("shareTemplate") Coroutine
      { server: String, vault: String, template: TemplateToShare ->
        on(server) { it.shareTemplate(vault, template.inCore()).fields() }
      }

    AsyncFunction("changeSharedTemplate") Coroutine
      { server: String, vault: String, id: String, template: TemplateToShare ->
        on(server) { it.changeSharedTemplate(vault, id, template.inCore()).fields() }
      }

    AsyncFunction("publicTemplates") Coroutine { server: String ->
      on(server) { known -> known.publicTemplates().map { it.fields() } }
    }

    AsyncFunction("openPublicTemplate") Coroutine { server: String, slug: String ->
      on(server) { it.openPublicTemplate(slug).fields() }
    }

    AsyncFunction("deviceId") Coroutine { server: String ->
      on(server) { it.deviceId() }
    }

    AsyncFunction("accessToken") Coroutine { server: String, refused: String? ->
      on(server) { it.accessToken(refused) }
    }

    AsyncFunction("vaultKey") Coroutine { server: String, id: String ->
      on(server) { it.vaultKey(id) }
    }
  }

  private fun ModuleDefinitionBuilder.themesAndMarketplace() {
    AsyncFunction("textChanges") Coroutine { before: String, after: String ->
      core { textChanges(before, after) }
    }

    AsyncFunction("changedWords") Coroutine { before: String, after: String ->
      core { changedWords(before, after) }
    }

    AsyncFunction("joinTypedText") Coroutine { base: String, typed: String, current: String ->
      core { joinTypedText(base, typed, current) }
    }

    AsyncFunction("readThemeManifest") Coroutine { source: String ->
      core { readThemeManifest(source).fields() }
    }

    AsyncFunction("builtinThemes") Coroutine { appearance: String ->
      core { builtinThemes(appearance) }
    }

    AsyncFunction("communityThemes") Coroutine
      { appearance: String, manifest: String, light: String, dark: String ->
        core { communityThemes(appearance, manifest, light, dark) }
      }

    AsyncFunction("permissionWords") Coroutine { names: List<String> ->
      core { permissionWords(names) }
    }

    AsyncFunction("openSavedMarketplace") Coroutine { ->
      core { marketplace.openSaved() }
    }

    AsyncFunction("refreshMarketplace") Coroutine { ->
      core { marketplace.refresh() }
    }

    AsyncFunction("savedBlocks") Coroutine { ->
      core { marketplace.savedBlocks()?.map { it.fields() } }
    }

    AsyncFunction("refreshBlocks") Coroutine { ->
      core { marketplace.refreshBlocks().map { it.fields() } }
    }

    AsyncFunction("installedItems") Coroutine { vault: String, kind: String ->
      within(vault) { open -> marketplace.installed(open, kindOf(kind)).map { it.fields() } }
    }

    AsyncFunction("browseMarketplace") Coroutine
      { vault: String?, kind: String, query: String, order: String ->
        core {
          marketplace
            .browse(
              vault?.let { openVaults.at(it) },
              kindOf(kind),
              query,
              ItemOrder.valueOf(order.uppercase()),
            )
            .map { it.fields() }
        }
      }

    AsyncFunction("marketplaceItem") Coroutine { vault: String?, kind: String, id: String ->
      core { marketplace.item(vault?.let { openVaults.at(it) }, kindOf(kind), id)?.fields() }
    }

    AsyncFunction("marketplaceReadme") Coroutine { kind: String, id: String ->
      core { marketplace.readme(kindOf(kind), id) }
    }

    AsyncFunction("installItem") Coroutine { vault: String, kind: String, id: String ->
      within(vault) { marketplace.install(it, kindOf(kind), id) }
    }

    AsyncFunction("uninstallItem") Coroutine { vault: String, kind: String, id: String ->
      within(vault) { marketplace.uninstall(it, kindOf(kind), id) }
    }

    AsyncFunction("cleanUpInstallations") Coroutine { vault: String ->
      within(vault) { marketplace.cleanUp(it) }
    }
  }

  private fun ModuleDefinitionBuilder.plugins() {
    AsyncFunction("openPlugins") Coroutine {
        vault: String, phone: String, rules: String, screen: String ->
      within(vault) { it.openPlugins(phone, rules, screen, pluginListenerOf(vault)) }
    }

    AsyncFunction("closePlugins") Coroutine { vault: String ->
      within(vault) { it.closePlugins() }
    }

    AsyncFunction("setPluginRules") Coroutine { vault: String, rules: String ->
      within(vault) { it.setPluginRules(rules) }
    }

    AsyncFunction("setPluginScreen") Coroutine { vault: String, screen: String ->
      within(vault) { it.setPluginScreen(screen) }
    }

    AsyncFunction("pluginState") Coroutine { vault: String ->
      within(vault) { it.pluginState() }
    }

    AsyncFunction("lookForPlugins") Coroutine { vault: String ->
      within(vault) { it.lookForPlugins() }
    }

    AsyncFunction("turnPluginOn") Coroutine {
        vault: String, plugin: String, accepted: List<String> ->
      within(vault) { it.turnPluginOn(plugin, accepted) }
    }

    AsyncFunction("turnPluginOff") Coroutine { vault: String, plugin: String ->
      within(vault) { it.turnPluginOff(plugin) }
    }

    AsyncFunction("pausePlugin") Coroutine { vault: String, plugin: String ->
      within(vault) { it.pausePlugin(plugin) }
    }

    AsyncFunction("forgetPlugin") Coroutine { vault: String, plugin: String ->
      within(vault) { it.forgetPlugin(plugin) }
    }

    AsyncFunction("pluginSettings") Coroutine { vault: String, plugin: String ->
      within(vault) { it.pluginSettings(plugin) }
    }

    AsyncFunction("setPluginSetting") Coroutine {
        vault: String, plugin: String, key: String, value: String ->
      within(vault) { it.setPluginSetting(plugin, key, value) }
    }

    AsyncFunction("runPluginCommand") Coroutine {
        vault: String, plugin: String, command: String, payload: String ->
      within(vault) { it.runPluginCommand(plugin, command, payload) }
    }

    AsyncFunction("showPluginView") Coroutine {
        vault: String, plugin: String, shown: String, view: String ->
      within(vault) { it.showPluginView(plugin, shown, view) }
    }

    AsyncFunction("actInPluginView") Coroutine {
        vault: String, plugin: String, shown: String, action: String, payload: String ->
      within(vault) { it.actInPluginView(plugin, shown, action, payload) }
    }

    AsyncFunction("hidePluginView") Coroutine { vault: String, plugin: String, shown: String ->
      within(vault) { it.hidePluginView(plugin, shown) }
    }

    AsyncFunction("answerPlugin") Coroutine {
        vault: String, id: Int, answer: String, error: String? ->
      within(vault) { it.answerPlugin(id.toUInt(), answer, error) }
    }

    AsyncFunction("savePlugins") Coroutine { vault: String ->
      within(vault) { it.savePlugins() }
    }
  }

  /** Rust calls it from its own threads. */
  private fun listenerOf(vault: String) = object : SyncListener {
    override fun tell(event: String) = sendEvent("sync", mapOf("vault" to vault, "event" to event))
  }

  /** Rust calls it from its own threads. */
  private fun pluginListenerOf(vault: String) = object : PluginListener {
    override fun tell(event: String) =
      sendEvent("plugins", mapOf("vault" to vault, "event" to event))
  }

  private suspend fun <T> on(address: String, ask: (Server) -> T): T =
    core { ask(servers.at(address)) }

  private suspend fun <T> within(location: String, ask: (OpenVault) -> T): T =
    core { ask(openVaults.at(location)) }
}

private class TemplateToShare : Record {
  @Field val kind: String = ""
  @Field val audience: String = ""
  @Field val groupId: String? = null
  @Field val name: String = ""
  @Field val description: String = ""
  @Field val includesSamples: Boolean = false
  @Field val content: String = ""

  fun inCore() = NewTemplate(
    kind = TemplateKind.valueOf(kind.uppercase()),
    audience = TemplateAudience.valueOf(audience.uppercase()),
    groupId = groupId,
    name = name,
    description = description,
    includesSamples = includesSamples,
    content = content,
  )
}

private suspend fun <T> core(call: () -> T): T = withContext(Dispatchers.IO) { answer(call) }

/** JavaScript gets the problem as the code of the error. */
private fun <T> answer(call: () -> T): T =
  try {
    call()
  } catch (error: CoreException.Failed) {
    throw CodedException(error.problem.inScript(), error.reason, error)
  }

/** `KEYS_LOCKED` as `keysLocked`. */
private fun Enum<*>.inScript(): String =
  name.lowercase().replace(Regex("_(.)")) { it.groupValues[1].uppercase() }

private fun kindOf(kind: String) = ItemKind.valueOf(kind.uppercase())

private fun BlockedItem.fields() = mapOf("id" to id, "reason" to reason, "versions" to versions)

private fun ItemGroup.fields() =
  mapOf("kind" to kind.inScript(), "items" to items.map { it.fields() })

private fun MarketplaceItem.fields() = mapOf(
  "id" to id,
  "name" to name,
  "author" to author,
  "description" to description,
  "listing" to listing?.fields(),
  "installed" to installed?.fields(),
  "update" to update,
  "canInstall" to canInstall,
  "refusal" to refusal,
  "takenBack" to takenBack.map { mapOf("versions" to it.versions, "reason" to it.reason) },
)

private fun InstalledItem.fields() = mapOf(
  "id" to id,
  "name" to name,
  "author" to author,
  "description" to description,
  "version" to version,
  "theme" to theme,
)

private fun ItemListing.fields() = mapOf(
  "version" to version,
  "source" to source,
  "requires" to requires,
  "isSupported" to isSupported,
  "permissions" to permissions,
  "published" to published,
  "downloads" to downloads,
  "isAvailable" to isAvailable,
)

private fun ConflictTexts.fields() = mapOf("local" to local, "remote" to remote)

private fun SyncedVersion.fields() = mapOf(
  "version" to version.toLong(),
  "authorName" to authorName,
  "isAuthorDeleted" to isAuthorDeleted,
  "deviceId" to deviceId,
  "deviceName" to deviceName,
  "createdAt" to createdAt,
)

private fun DeletedFile.fields() = mapOf(
  "path" to path,
  "version" to version.toLong(),
  "deletedAt" to deletedAt,
)

private fun FileOrigin.fields() = mapOf(
  "createdAt" to createdAt,
  "createdBy" to createdBy,
  "editedAt" to editedAt,
  "editedBy" to editedBy,
  "deviceId" to deviceId,
)

private fun VaultIdentity.fields() = mapOf("id" to id, "name" to name)

private fun VaultEntry.fields() = mapOf(
  "path" to path,
  "diskPath" to diskPath,
  "isFolder" to isFolder,
  "size" to size,
  "modified" to modified,
  "created" to created,
)

private fun TextFile.fields() = mapOf(
  "text" to text,
  "revision" to revision,
  "size" to size,
  "modified" to modified,
  "created" to created,
)

private fun KeptVersion.fields() = mapOf(
  "id" to id,
  "saved" to saved,
  "reason" to reason.inScript(),
  "size" to size,
  "hash" to hash,
)

private fun typedStart(kind: String, query: String) = when (kind) {
  "link" -> TypedStart.Link(query)
  "tag" -> TypedStart.Tag(query)
  else -> TypedStart.Command(query)
}

private fun NoteSuggestion.fields() = mapOf(
  "parts" to parts.map { it.fields() },
  "detail" to detail,
  "icon" to icon,
  "text" to (choice as? SuggestionChoice.Text)?.text,
  "command" to (choice as? SuggestionChoice.Command)?.command,
)

private fun PassagePart.fields() = mapOf("text" to text, "isMatch" to isMatch)

private fun FoundNote.fields() = mapOf(
  "path" to path,
  "title" to title,
  "folder" to folder,
  "matches" to matches.toInt(),
  "passages" to passages.map { passage ->
    mapOf(
      "line" to passage.line.toInt(),
      "parts" to passage.parts.map { it.fields() },
    )
  },
)

private fun VaultTag.fields() =
  mapOf("tag" to tag, "notes" to notes.toInt(), "notesWithin" to notesWithin.toInt())

private fun TaggedNote.fields() = mapOf("path" to path, "tags" to tags)

private fun Backlink.fields() = mapOf("path" to path, "title" to title, "passage" to passage)

private fun LinkEnd.fields() =
  mapOf("path" to path, "isMissing" to isMissing, "line" to line?.toInt())

private fun PropertyUse.fields() =
  mapOf("notes" to notes.toInt(), "values" to values.mapValues { it.value.toInt() })

private fun NoteSummary.fields() = mapOf(
  "path" to path,
  "title" to title,
  "folder" to folder,
  "modified" to modified,
  "firstLine" to firstLine,
)

private fun ThemeManifest.fields() = mapOf(
  "id" to id,
  "name" to name,
  "displayName" to displayName,
  "version" to version,
  "light" to light,
  "dark" to dark,
)

private fun Account.fields() = mapOf(
  "userId" to userId,
  "email" to email,
  "displayName" to displayName,
  "hasKeys" to hasKeys,
)

private fun ServerVault.fields() = mapOf(
  "id" to id,
  "name" to name,
  "role" to role,
  "protection" to protection.inScript(),
  "access" to access.inScript(),
  "teamId" to teamId,
  "memberCount" to memberCount?.toLong(),
  "noteCount" to noteCount?.toLong(),
)

private fun InvitePreview.fields() = mapOf(
  "vaultName" to vaultName,
  "inviterName" to inviterName,
  "role" to role,
)

private fun AccountDevice.fields() = mapOf(
  "id" to id,
  "name" to name,
  "lastSeenAt" to lastSeenAt,
  "isRevoked" to isRevoked,
  "isThisOne" to isThisOne,
)

private fun VaultPeople.fields() = mapOf(
  "members" to members.map { it.fields() },
  "groups" to groups.map { it.fields() },
  "invites" to invites.map { it.fields() },
  "presence" to presence.map { it.fields() },
)

private fun VaultMember.fields() = mapOf(
  "userId" to userId,
  "email" to email,
  "displayName" to displayName,
  "avatarUrl" to avatarUrl,
  "role" to role,
  "joinedAt" to joinedAt,
)

private fun MemberGroup.fields() = mapOf("id" to id, "name" to name, "memberIds" to memberIds)

private fun PendingInvite.fields() = mapOf(
  "id" to id,
  "email" to email,
  "role" to role,
  "expiresAt" to expiresAt,
)

private fun NotePresence.fields() =
  mapOf("userId" to userId, "path" to path, "canWrite" to canWrite)

private fun PublicNote.fields() = mapOf("id" to id, "path" to path, "link" to link)

private fun SharedTemplate.fields() = mapOf(
  "id" to id,
  "kind" to kind.inScript(),
  "audience" to audience.inScript(),
  "groupId" to groupId,
  "groupName" to groupName,
  "ownerName" to ownerName,
  "name" to name,
  "description" to description,
  "version" to version.toLong(),
  "link" to link,
  "updatedAt" to updatedAt,
)

private fun PublicTemplate.fields() = mapOf(
  "slug" to slug,
  "kind" to kind.inScript(),
  "name" to name,
  "description" to description,
  "ownerName" to ownerName,
  "version" to version.toLong(),
  "fileCount" to fileCount.toLong(),
  "updatedAt" to updatedAt,
)

private fun OpenedTemplate.fields() = mapOf("template" to template.fields(), "content" to content)
