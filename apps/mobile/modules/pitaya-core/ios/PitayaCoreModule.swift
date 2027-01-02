import ExpoModulesCore
import Foundation

public final class PitayaCoreModule: Module {
	private let servers = Servers()
	let openVaults = OpenVaults()
	private let marketplace = SharedMarketplace()
	private let importing = RunningImport()
	/// The default queue of Expo runs one call at a time for all modules, and these wait for a server.
	private let work = DispatchQueue(
		label: "app.pitaya.core", qos: .userInitiated, attributes: .concurrent)

	public func definition() -> ModuleDefinition {
		Name("PitayaCore")

		Events("sync", "plugins")

		AsyncFunction("recentNotes") { (vault: String, limit: UInt32) in
			try core { try recentNotes(vault: vault, limit: limit).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("vaultIdentity") { (vault: String) in
			try within(vault) { try $0.identity().fields }
		}.runOnQueue(work)

		AsyncFunction("setVaultName") { (vault: String, name: String?) in
			try within(vault) { try $0.setName(name: name) }
		}.runOnQueue(work)

		AsyncFunction("vaultEntries") { (vault: String) in
			try within(vault) { try $0.entries().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("listFolder") { (vault: String, folder: String) in
			try within(vault) { try $0.list(folder: folder).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("statEntry") { (vault: String, path: String) in
			try within(vault) { try $0.stat(path: path).fields }
		}.runOnQueue(work)

		AsyncFunction("readText") { (vault: String, path: String) in
			try within(vault) { try $0.readText(path: path).fields }
		}.runOnQueue(work)

		AsyncFunction("readTexts") { (vault: String, paths: [String]) in
			try within(vault) { $0.readTexts(paths: paths).map { $0?.fields } }
		}.runOnQueue(work)

		AsyncFunction("readBytes") { (vault: String, path: String) in
			try within(vault) { try $0.readBytes(path: path) }
		}.runOnQueue(work)

		AsyncFunction("writeText") { (vault: String, path: String, text: String, isTyping: Bool) in
			try within(vault) { try $0.writeText(path: path, text: text, isTyping: isTyping).fields }
		}.runOnQueue(work)

		AsyncFunction("editText") { (vault: String, path: String, base: String, text: String) in
			try within(vault) { try $0.editText(path: path, base: base, text: text) }
		}.runOnQueue(work)

		AsyncFunction("writeBytes") { (vault: String, path: String, bytes: Data) in
			try within(vault) { try $0.writeBytes(path: path, bytes: bytes) }
		}.runOnQueue(work)

		AsyncFunction("createFolder") { (vault: String, path: String) in
			try within(vault) { try $0.createFolder(path: path) }
		}.runOnQueue(work)

		AsyncFunction("renameEntry") { (vault: String, from: String, to: String) in
			try within(vault) { try $0.rename(from: from, to: to) }
		}.runOnQueue(work)

		AsyncFunction("deleteEntry") { (vault: String, path: String) in
			try within(vault) { try $0.delete(path: path) }
		}.runOnQueue(work)

		AsyncFunction("searchNotes") { (vault: String, query: String, limit: UInt32) in
			try within(vault) { try $0.search(query: query, limit: limit).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("searchNoteNames") { (vault: String, query: String, limit: UInt32) in
			try within(vault) { try $0.searchNames(query: query, limit: limit).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("unlinkedMentions") {
			(vault: String, note: String, linked: [String], limit: UInt32) in
			try within(vault) {
				try $0.unlinkedMentions(path: note, linked: linked, limit: limit).map(\.fields)
			}
		}.runOnQueue(work)

		AsyncFunction("vaultTags") { (vault: String) in
			try within(vault) { try $0.tags().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("taggedNotes") { (vault: String, tag: String) in
			try within(vault) { try $0.taggedNotes(tag: tag).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("backlinks") { (vault: String, note: String) in
			try within(vault) { try $0.backlinks(path: note).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("followLink") { (vault: String, note: String, target: String, isWiki: Bool) in
			try within(vault) { try $0.followLink(from: note, target: target, isWiki: isWiki).fields }
		}.runOnQueue(work)

		AsyncFunction("findPicture") { (vault: String, note: String, destination: String) in
			try within(vault) { try $0.findPicture(from: note, destination: destination) }
		}.runOnQueue(work)

		AsyncFunction("suggest") { (vault: String, note: String, kind: String, query: String) in
			try within(vault) { try $0.suggest(note: note, typed: typedStart(kind, query)).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("taskLists") { (vault: String, today: String) in
			try within(vault) { try $0.taskLists(today: today) }
		}.runOnQueue(work)

		AsyncFunction("planReminders") { (vault: String, now: String, settings: String) in
			try within(vault) { try $0.planReminders(now: now, settings: settings) }
		}.runOnQueue(work)

		AsyncFunction("databases") { (vault: String) in
			try within(vault) { try $0.databases() }
		}.runOnQueue(work)

		AsyncFunction("plainFolders") { (vault: String, most: UInt32) in
			try within(vault) { try $0.plainFolders(most: most) }
		}.runOnQueue(work)

		AsyncFunction("galleryPictures") { (vault: String, notes: [String], property: String?) in
			try within(vault) { try $0.galleryPictures(notes: notes, property: property) }
		}.runOnQueue(work)

		AsyncFunction("databasePage") {
			(vault: String, folder: String, view: String?, search: String, reader: String) in
			try within(vault) {
				try $0.databasePage(folder: folder, view: view, search: search, reader: reader)
			}
		}.runOnQueue(work)

		AsyncFunction("addDatabaseRow") {
			(
				vault: String, folder: String, view: String, group: String?, template: String?,
				reader: String
			) in
			try within(vault) {
				try $0.addDatabaseRow(
					folder: folder, view: view, group: group, template: template, reader: reader)
			}
		}.runOnQueue(work)

		AsyncFunction("createDatabase") {
			(vault: String, parent: String, name: String, preset: String, hasSamples: Bool) in
			try within(vault) {
				try $0.createDatabase(parent: parent, name: name, preset: preset, hasSamples: hasSamples)
			}
		}.runOnQueue(work)

		AsyncFunction("detachedDatabase") { (vault: String, folder: String) in
			try within(vault) { try $0.detachedDatabase(folder: folder) }
		}.runOnQueue(work)

		AsyncFunction("rowTemplate") { (vault: String, note: String) in
			try within(vault) { try $0.rowTemplate(note: note) }
		}.runOnQueue(work)

		AsyncFunction("databasePreset") {
			(vault: String, folder: String, hint: String?, hasTemplates: Bool, hasExamples: Bool) in
			try within(vault) {
				try $0.databasePreset(
					folder: folder, hint: hint, hasTemplates: hasTemplates, hasExamples: hasExamples)
			}
		}.runOnQueue(work)

		AsyncFunction("sharedProperties") { (vault: String, note: String) in
			try within(vault) { try $0.sharedProperties(note: note) }
		}.runOnQueue(work)

		AsyncFunction("noteProperties") {
			(vault: String, note: String, text: String, context: String) in
			try within(vault) { try $0.noteProperties(note: note, text: text, context: context) }
		}.runOnQueue(work)

		AsyncFunction("editProperty") { (vault: String, text: String, key: String, edit: String) in
			try within(vault) { try $0.editProperty(text: text, key: key, edit: edit) }
		}.runOnQueue(work)

		AsyncFunction("stampNote") {
			(vault: String, text: String, write: Write, author: String?) in
			try within(vault) { try $0.stampNote(text: text, write: write.inCore, author: author) }
		}.runOnQueue(work)

		AsyncFunction("tagColors") { (vault: String) in
			try within(vault) { try $0.tagColors() }
		}.runOnQueue(work)

		AsyncFunction("changeTagColors") {
			(vault: String, cleared: [String], chosen: [String: String]) in
			try within(vault) { try $0.changeTagColors(cleared: cleared, chosen: chosen) }
		}.runOnQueue(work)

		AsyncFunction("defineProperty") { (vault: String, name: String, kind: String) in
			try within(vault) { try $0.defineProperty(name: name, kind: kind) }
		}.runOnQueue(work)

		AsyncFunction("changeProperty") {
			(vault: String, key: String, kind: String, change: String) in
			try within(vault) { try $0.changeProperty(key: key, kind: kind, change: change) }
		}.runOnQueue(work)

		AsyncFunction("templates") { (vault: String, team: String, timeZone: String) in
			try within(vault) { try $0.templates(team: team, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("createTemplate") { (vault: String, draft: String) in
			try within(vault) { try $0.createTemplate(draft: draft) }
		}.runOnQueue(work)

		AsyncFunction("placeTemplate") { (vault: String, id: String, folder: String, file: String) in
			try within(vault) { try $0.placeTemplate(id: id, folder: folder, file: file) }
		}.runOnQueue(work)

		AsyncFunction("deleteTemplate") { (vault: String, id: String) in
			try within(vault) { try $0.deleteTemplate(id: id) }
		}.runOnQueue(work)

		AsyncFunction("templatePlace") { (vault: String, template: String, title: String, timeZone: String) in
			try within(vault) { try $0.templatePlace(template: template, title: title, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("previewTemplate") { (vault: String, source: String, request: String, timeZone: String) in
			try within(vault) { try $0.previewTemplate(source: source, request: request, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("noteFromTemplate") { (vault: String, source: String, request: String, timeZone: String) in
			try within(vault) { try $0.noteFromTemplate(source: source, request: request, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("dailyNotePath") { (vault: String, settings: String, timeZone: String) in
			try within(vault) { try $0.dailyNotePath(settings: settings, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("openDailyNote") { (vault: String, settings: String, timeZone: String) in
			try within(vault) { try $0.openDailyNote(settings: settings, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("rememberSharedDatabase") { (vault: String, folder: String, share: String) in
			try within(vault) { try $0.rememberSharedDatabase(folder: folder, share: share) }
		}.runOnQueue(work)

		AsyncFunction("templateExamples") { (vault: String, template: String, title: String, timeZone: String) in
			try within(vault) { try $0.templateExamples(template: template, title: title, timeZone: timeZone) }
		}.runOnQueue(work)

		AsyncFunction("addPublicTemplate") {
			(vault: String, bundle: String, slug: String, version: Int) in
			try within(vault) {
				try $0.addPublicTemplate(bundle: bundle, slug: slug, version: UInt32(version))
			}
		}.runOnQueue(work)

		AsyncFunction("insertTemplate") {
			(vault: String, source: String, text: String, title: String, offset: Int?, timeZone: String) in
			try within(vault) {
				try $0.insertTemplate(
					source: source, text: text, title: title, offset: offset.map(UInt32.init),
					timeZone: timeZone)
			}
		}.runOnQueue(work)

		AsyncFunction("bookmarks") { (vault: String) in
			try within(vault) { try $0.bookmarks() }
		}.runOnQueue(work)

		AsyncFunction("setBookmark") { (vault: String, path: String, isBookmarked: Bool) in
			try within(vault) { try $0.setBookmark(path: path, isBookmarked: isBookmarked) }
		}.runOnQueue(work)

		AsyncFunction("moveBookmark") { (vault: String, from: String, to: String) in
			try within(vault) { try $0.moveBookmark(from: from, to: to) }
		}.runOnQueue(work)

		AsyncFunction("reorderBookmark") { (vault: String, path: String, index: Int) in
			try within(vault) { try $0.reorderBookmark(path: path, index: UInt32(index)) }
		}.runOnQueue(work)

		AsyncFunction("noteComments") { (vault: String, note: String) in
			try within(vault) { try $0.noteComments(note: note) }
		}.runOnQueue(work)

		AsyncFunction("replyToComment") {
			(vault: String, note: String, thread: String, author: String?, text: String, people: String) in
			try within(vault) {
				try $0.replyToComment(
					note: note, thread: thread, author: author, text: text, people: people)
			}
		}.runOnQueue(work)

		AsyncFunction("resolveComment") {
			(vault: String, note: String, thread: String, author: String?, isResolved: Bool) in
			try within(vault) {
				try $0.resolveComment(
					note: note, thread: thread, author: author, isResolved: isResolved)
			}
		}.runOnQueue(work)

		AsyncFunction("commentNews") { (vault: String, path: String, person: String, since: Double) in
			try within(vault) { try $0.commentNews(path: path, person: person, since: Int64(since)) }
		}.runOnQueue(work)

		AsyncFunction("noteMentions") { (vault: String, note: String, name: String) in
			try within(vault) { try $0.noteMentions(note: note, name: name) }
		}.runOnQueue(work)

		AsyncFunction("settings") { (vault: String) in
			try within(vault) { try $0.settings() }
		}.runOnQueue(work)

		AsyncFunction("changeSettings") { (vault: String, changes: String) in
			try within(vault) { try $0.changeSettings(changes: changes) }
		}.runOnQueue(work)

		AsyncFunction("deviceSettings") { (folder: String) in
			try core { try deviceSettings(folder: folder) }
		}.runOnQueue(work)

		AsyncFunction("changeDeviceSettings") { (folder: String, changes: String) in
			try core { try changeDeviceSettings(folder: folder, changes: changes) }
		}.runOnQueue(work)

		AsyncFunction("inspectImportFolder") { (location: String) in
			try core { try inspectImportFolder(location: location) }
		}.runOnQueue(work)

		AsyncFunction("inspectImportFile") { (location: String) in
			try core { try inspectImportFile(location: location) }
		}.runOnQueue(work)

		AsyncFunction("previewImportFile") { (location: String) in
			try core { try previewImportFile(location: location) }
		}.runOnQueue(work)

		AsyncFunction("importFiles") { (vault: String, folder: String, files: String) in
			try within(vault) { try $0.importFiles(folder: folder, files: files) }
		}.runOnQueue(work)

		AsyncFunction("addFile") {
			(vault: String, folder: String, name: String, location: String) in
			try within(vault) {
				try $0.addFile(folder: folder, name: name, location: location)
			}
		}.runOnQueue(work)

		AsyncFunction("importObsidian") {
			(vault: String, location: String, folder: String, usesSettings: Bool) in
			let progress = importing.start()
			return try within(vault) {
				try $0.importObsidian(
					location: location, folder: folder, usesSettings: usesSettings, progress: progress)
			}
		}.runOnQueue(work)

		AsyncFunction("useObsidianSettings") { (vault: String) in
			try within(vault) { try $0.useObsidianSettings() }
		}.runOnQueue(work)

		Function("importedFiles") { Int(importing.current?.done() ?? 0) }

		Function("cancelImport") { importing.current?.cancel() }

		Function("portableName") { (title: String) in portableName(title: title) }

		AsyncFunction("exportHtml") { (vault: String, path: String, text: String) in
			try within(vault) { try $0.exportHtml(path: path, text: text) }
		}.runOnQueue(work)

		AsyncFunction("exportCsv") { (vault: String, path: String, text: String) in
			try within(vault) { try $0.exportCsv(path: path, text: text) }
		}.runOnQueue(work)

		Function("defaultSettings") { try core { try defaultSettings() } }

		Function("findEmoji") { (query: String) in try core { try findEmoji(query: query) } }

		Function("readTeamTemplate") { (bundle: String, remote: String, updatedAt: String) in
			try core { try readTeamTemplate(bundle: bundle, remote: remote, updatedAt: updatedAt) }
		}

		Function("readSharedPreset") { (bundle: String) in
			try core { try readSharedPreset(bundle: bundle) }
		}

		Function("sharePreset") { (preset: String) in try core { try sharePreset(preset: preset) } }

		Function("templatePage") { (text: String) in try core { try templatePage(text: text) } }

		Function("changeDatabase") { (text: String, change: String) in
			try core { try changeDatabase(text: text, change: change) }
		}

		Function("tagPalette") {
			tagPalette().map { ["name": $0.name, "color": $0.color] }
		}

		Function("isDatabaseText") { (text: String) in
			isDatabaseText(text: text)
		}

		Function("databasePresets") {
			try core { try databasePresets() }
		}

		Function("readDatabasePreset") { (text: String) in
			try core { try readDatabasePreset(text: text) }
		}

		Function("reminderActions") {
			try core { try reminderActions() }
		}

		Function("readTaskForm") {
			(source: String?, text: String, answers: String, today: String, settings: String) in
			try core {
				try readTaskForm(
					source: source, text: text, answers: answers, today: today, settings: settings)
			}
		}

		Function("changeTask") {
			(
				text: String, line: UInt32, source: String, change: String, today: String,
				settings: String
			) in
			try core {
				try changeTask(
					text: text, line: line, source: source, change: change, today: today,
					settings: settings)
			}
		}

		Function("addTask") {
			(inbox: String, text: String, answers: String, today: String, settings: String) in
			try core {
				try addTask(
					inbox: inbox, text: text, answers: answers, today: today, settings: settings)
			}
		}

		Function("answerReminder") {
			(text: String, reminder: String, action: String, now: String, settings: String) in
			try core {
				try answerReminder(
					text: text, reminder: reminder, action: action, now: now, settings: settings)
			}
		}

		AsyncFunction("propertyUses") { (vault: String, keys: [String]) in
			try within(vault) { try $0.propertyUses(keys: keys).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("noteVersions") { (vault: String, note: String) in
			try within(vault) { try $0.versions(note: note).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("readNoteVersion") { (vault: String, note: String, id: String) in
			try within(vault) { try $0.readVersion(note: note, id: id) }
		}.runOnQueue(work)

		AsyncFunction("keepNoteVersion") { (vault: String, note: String, text: String, reason: KeptReason) in
			try within(vault) { try $0.keepVersion(note: note, text: text, reason: reason.inCore) }
		}.runOnQueue(work)

		AsyncFunction("startSync") {
			(vault: String, server: String, id: String, oldState: String?) in
			try self.on(server) { server in
				let listener = SyncEvents { [weak self] event in
					self?.sendEvent("sync", ["vault": vault, "event": event])
				}
				try openVaults.at(vault).startSync(
					server: server, id: id, oldState: oldState, listener: listener)
			}
		}.runOnQueue(work)

		AsyncFunction("knownAccess") { (vault: String) in
			try within(vault) { try $0.knownAccess() }
		}.runOnQueue(work)

		AsyncFunction("stopSync") { (vault: String, isUnlinked: Bool) in
			try within(vault) { try $0.stopSync(isUnlinked: isUnlinked) }
		}.runOnQueue(work)

		AsyncFunction("pauseSync") { (vault: String, isPaused: Bool) in
			try within(vault) { $0.pauseSync(isPaused: isPaused) }
		}.runOnQueue(work)

		AsyncFunction("syncNow") { (vault: String) in
			try within(vault) { $0.syncNow() }
		}.runOnQueue(work)

		AsyncFunction("setUnsavedNotes") { (vault: String, notes: [String]) in
			try within(vault) { try $0.setUnsavedNotes(notes: notes) }
		}.runOnQueue(work)

		AsyncFunction("setSyncPreferences") { (vault: String, preferences: String) in
			try within(vault) { try $0.setSyncPreferences(preferences: preferences) }
		}.runOnQueue(work)

		AsyncFunction("conflictTexts") { (vault: String, note: String) in
			try within(vault) { try $0.conflictTexts(note: note).fields }
		}.runOnQueue(work)

		AsyncFunction("resolveConflict") {
			(vault: String, note: String, side: DecidedSide, text: String?) in
			try within(vault) { try $0.resolveConflict(note: note, kept: side.inCore(text)) }
		}.runOnQueue(work)

		AsyncFunction("syncedVersions") { (vault: String, path: String) in
			try within(vault) { try $0.syncedVersions(path: path).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("readSyncedVersion") { (vault: String, path: String, version: UInt32) in
			try within(vault) { try $0.readSyncedVersion(path: path, version: version) }
		}.runOnQueue(work)

		AsyncFunction("restoreSyncedVersion") { (vault: String, path: String, version: UInt32?) in
			try within(vault) { try $0.restoreSyncedVersion(path: path, version: version) }
		}.runOnQueue(work)

		AsyncFunction("deletedFiles") { (vault: String) in
			try within(vault) { try $0.deletedFiles().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("fileOrigin") { (vault: String, path: String) in
			try within(vault) { try $0.fileOrigin(path: path)?.fields }
		}.runOnQueue(work)

		AsyncFunction("checkServer") { (server: String) in
			try self.on(server) { server in
				try server.check()
				return server.address()
			}
		}.runOnQueue(work)

		AsyncFunction("account") { (server: String) in
			try self.on(server) { try $0.account()?.fields }
		}.runOnQueue(work)

		AsyncFunction("removedFrom") { (server: String) in
			try self.on(server) { try $0.removedFrom() }
		}.runOnQueue(work)

		AsyncFunction("deletedAccount") { (server: String) in
			try self.on(server) { try $0.deletedAccount() }
		}.runOnQueue(work)

		AsyncFunction("beginSignIn") { (server: String, registers: Bool) in
			try self.on(server) { try $0.beginSignIn(registers: registers) }
		}.runOnQueue(work)

		AsyncFunction("finishSignIn") { (server: String, link: String) in
			try self.on(server) { try $0.finishSignIn(link: link).fields }
		}.runOnQueue(work)

		AsyncFunction("signOut") { (server: String, everywhere: Bool) in
			try self.on(server) { try $0.signOut(everywhere: everywhere) }
		}.runOnQueue(work)

		AsyncFunction("accountPage") { (server: String) in
			try self.on(server) { try $0.accountPage() }
		}.runOnQueue(work)

		AsyncFunction("unlockKeys") { (server: String, typed: String) in
			try self.on(server) { try $0.unlockKeys(typed: typed) }
		}.runOnQueue(work)

		AsyncFunction("vaults") { (server: String) in
			try self.on(server) { try $0.vaults().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("createVault") { (server: String, id: String, name: String, protection: String) in
			try self.on(server) { server in
				let protection: Protection = protection == "private" ? .private : .standard
				return try server.createVault(id: id, name: name, protection: protection).fields
			}
		}.runOnQueue(work)

		AsyncFunction("deleteVault") { (server: String, id: String) in
			try self.on(server) { try $0.deleteVault(id: id) }
		}.runOnQueue(work)

		AsyncFunction("vaultAccess") { (server: String, id: String) in
			try self.on(server) { "\(try $0.vaultAccess(id: id))" }
		}.runOnQueue(work)

		AsyncFunction("invite") {
			(server: String, vault: String, id: String, email: String, role: InvitedRole, note: String?)
			in
			try self.on(server) {
				try $0.invite(vault: vault, id: id, email: email, role: role.inCore, note: note)
			}
		}.runOnQueue(work)

		AsyncFunction("acceptInvite") { (server: String, token: String, key: String?) in
			try self.on(server) { try $0.acceptInvite(token: token, key: key).fields }
		}.runOnQueue(work)

		AsyncFunction("previewInvite") { (server: String, token: String) in
			try self.on(server) { try $0.previewInvite(token: token).fields }
		}.runOnQueue(work)

		AsyncFunction("cancelInvite") { (server: String, vault: String, id: String) in
			try self.on(server) { try $0.cancelInvite(vault: vault, id: id) }
		}.runOnQueue(work)

		AsyncFunction("plan") { (server: String) in
			try self.on(server) { try $0.plan().map { "\($0)" } }
		}.runOnQueue(work)

		AsyncFunction("devices") { (server: String) in
			try self.on(server) { try $0.devices().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("vaultPeople") { (server: String, vault: String) in
			try self.on(server) { try $0.vaultPeople(vault: vault).fields }
		}.runOnQueue(work)

		AsyncFunction("setMemberRole") {
			(server: String, vault: String, member: String, role: InvitedRole) in
			try self.on(server) {
				try $0.setMemberRole(vault: vault, member: member, role: role.inCore)
			}
		}.runOnQueue(work)

		AsyncFunction("removeMember") { (server: String, vault: String, member: String) in
			try self.on(server) { try $0.removeMember(vault: vault, member: member) }
		}.runOnQueue(work)

		AsyncFunction("createGroup") { (server: String, vault: String, name: String) in
			try self.on(server) { try $0.createGroup(vault: vault, name: name).fields }
		}.runOnQueue(work)

		AsyncFunction("deleteGroup") { (server: String, vault: String, id: String) in
			try self.on(server) { try $0.deleteGroup(vault: vault, id: id) }
		}.runOnQueue(work)

		AsyncFunction("publicNotes") { (server: String, vault: String) in
			try self.on(server) { try $0.publicNotes(vault: vault).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("publishNote") {
			(server: String, vault: String, path: String, page: String) in
			try self.on(server) { try $0.publishNote(vault: vault, path: path, page: page).fields }
		}.runOnQueue(work)

		AsyncFunction("publishNoteAgain") {
			(server: String, vault: String, id: String, path: String, link: String?, page: String) in
			try self.on(server) {
				let note = PublicNote(id: id, path: path, link: link)
				return try $0.publishNoteAgain(vault: vault, note: note, page: page).fields
			}
		}.runOnQueue(work)

		AsyncFunction("stopPublishing") { (server: String, vault: String, id: String) in
			try self.on(server) { try $0.stopPublishing(vault: vault, id: id) }
		}.runOnQueue(work)

		AsyncFunction("sharedPage") { (server: String, id: String, key: String) in
			try self.on(server) { try $0.sharedPage(id: id, key: key) }
		}.runOnQueue(work)

		AsyncFunction("teamTemplates") { (server: String, vault: String) in
			try self.on(server) { try $0.teamTemplates(vault: vault).map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("teamTemplateContent") { (server: String, vault: String, id: String) in
			try self.on(server) { try $0.teamTemplateContent(vault: vault, id: id) }
		}.runOnQueue(work)

		AsyncFunction("shareTemplate") {
			(server: String, vault: String, template: TemplateToShare) in
			try self.on(server) {
				try $0.shareTemplate(vault: vault, template: template.inCore).fields
			}
		}.runOnQueue(work)

		AsyncFunction("changeSharedTemplate") {
			(server: String, vault: String, id: String, template: TemplateToShare) in
			try self.on(server) {
				try $0.changeSharedTemplate(vault: vault, id: id, template: template.inCore).fields
			}
		}.runOnQueue(work)

		AsyncFunction("publicTemplates") { (server: String) in
			try self.on(server) { try $0.publicTemplates().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("openPublicTemplate") { (server: String, slug: String) in
			try self.on(server) { try $0.openPublicTemplate(slug: slug).fields }
		}.runOnQueue(work)

		AsyncFunction("deviceId") { (server: String) in
			try self.on(server) { try $0.deviceId() }
		}.runOnQueue(work)

		AsyncFunction("accessToken") { (server: String, refused: String?) in
			try self.on(server) { try $0.accessToken(refused: refused) }
		}.runOnQueue(work)

		AsyncFunction("vaultKey") { (server: String, id: String) in
			try self.on(server) { try $0.vaultKey(id: id) }
		}.runOnQueue(work)

		AsyncFunction("textChanges") { (before: String, after: String) in
			try core { try textChanges(before: before, after: after) }
		}.runOnQueue(work)

		AsyncFunction("changedWords") { (before: String, after: String) in
			try core { try changedWords(before: before, after: after) }
		}.runOnQueue(work)

		AsyncFunction("joinTypedText") { (base: String, typed: String, current: String) in
			joinTypedText(base: base, typed: typed, current: current)
		}.runOnQueue(work)

		AsyncFunction("readThemeManifest") { (source: String) in
			try core { try readThemeManifest(source: source).fields }
		}.runOnQueue(work)

		AsyncFunction("builtinThemes") { (appearance: String) in
			try core { try builtinThemes(appearance: appearance) }
		}.runOnQueue(work)

		AsyncFunction("communityThemes") {
			(appearance: String, manifest: String, light: String, dark: String) in
			try core {
				try communityThemes(appearance: appearance, manifest: manifest, light: light, dark: dark)
			}
		}.runOnQueue(work)

		AsyncFunction("permissionWords") { (names: [String]) in
			permissionWords(names: names)
		}.runOnQueue(work)

		AsyncFunction("openSavedMarketplace") {
			try core { try marketplace.get().openSaved() }
		}.runOnQueue(work)

		AsyncFunction("refreshMarketplace") {
			try core { try marketplace.get().refresh() }
		}.runOnQueue(work)

		AsyncFunction("savedBlocks") {
			try core { try marketplace.get().savedBlocks()?.map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("refreshBlocks") {
			try core { try marketplace.get().refreshBlocks().map(\.fields) }
		}.runOnQueue(work)

		AsyncFunction("installedItems") { (vault: String, kind: MarketplaceKind) in
			try within(vault) {
				try marketplace.get().installed(vault: $0, kind: kind.inCore).map(\.fields)
			}
		}.runOnQueue(work)

		AsyncFunction("browseMarketplace") {
			(vault: String?, kind: MarketplaceKind, query: String, order: MarketplaceOrder) in
			try core {
				try marketplace.get().browse(
					vault: vault.map(openVaults.at), kind: kind.inCore, query: query, order: order.inCore
				).map(\.fields)
			}
		}.runOnQueue(work)

		AsyncFunction("marketplaceItem") { (vault: String?, kind: MarketplaceKind, id: String) in
			try core {
				try marketplace.get().item(
					vault: vault.map(openVaults.at), kind: kind.inCore, id: id
				)?.fields
			}
		}.runOnQueue(work)

		AsyncFunction("marketplaceReadme") { (kind: MarketplaceKind, id: String) in
			try core { try marketplace.get().readme(kind: kind.inCore, id: id) }
		}.runOnQueue(work)

		AsyncFunction("installItem") { (vault: String, kind: MarketplaceKind, id: String) in
			try within(vault) { try marketplace.get().install(vault: $0, kind: kind.inCore, id: id) }
		}.runOnQueue(work)

		AsyncFunction("uninstallItem") { (vault: String, kind: MarketplaceKind, id: String) in
			try within(vault) { try marketplace.get().uninstall(vault: $0, kind: kind.inCore, id: id) }
		}.runOnQueue(work)

		AsyncFunction("cleanUpInstallations") { (vault: String) in
			try within(vault) { try marketplace.get().cleanUp(vault: $0) }
		}.runOnQueue(work)

		AsyncFunction("openPlugins") { (vault: String, phone: String, rules: String, screen: String) in
			let listener = PluginEvents { [weak self] event in
				self?.sendEvent("plugins", ["vault": vault, "event": event])
			}
			try within(vault) {
				try $0.openPlugins(phone: phone, rules: rules, screen: screen, listener: listener)
			}
		}.runOnQueue(work)

		AsyncFunction("closePlugins") { (vault: String) in
			try within(vault) { $0.closePlugins() }
		}.runOnQueue(work)

		AsyncFunction("setPluginRules") { (vault: String, rules: String) in
			try within(vault) { try $0.setPluginRules(rules: rules) }
		}.runOnQueue(work)

		AsyncFunction("setPluginScreen") { (vault: String, screen: String) in
			try within(vault) { try $0.setPluginScreen(screen: screen) }
		}.runOnQueue(work)

		AsyncFunction("pluginState") { (vault: String) in
			try within(vault) { try $0.pluginState() }
		}.runOnQueue(work)

		AsyncFunction("lookForPlugins") { (vault: String) in
			try within(vault) { try $0.lookForPlugins() }
		}.runOnQueue(work)

		AsyncFunction("turnPluginOn") { (vault: String, plugin: String, accepted: [String]) in
			try within(vault) { try $0.turnPluginOn(plugin: plugin, accepted: accepted) }
		}.runOnQueue(work)

		AsyncFunction("turnPluginOff") { (vault: String, plugin: String) in
			try within(vault) { try $0.turnPluginOff(plugin: plugin) }
		}.runOnQueue(work)

		AsyncFunction("pausePlugin") { (vault: String, plugin: String) in
			try within(vault) { try $0.pausePlugin(plugin: plugin) }
		}.runOnQueue(work)

		AsyncFunction("forgetPlugin") { (vault: String, plugin: String) in
			try within(vault) { try $0.forgetPlugin(plugin: plugin) }
		}.runOnQueue(work)

		AsyncFunction("pluginSettings") { (vault: String, plugin: String) in
			try within(vault) { try $0.pluginSettings(plugin: plugin) }
		}.runOnQueue(work)

		AsyncFunction("setPluginSetting") { (vault: String, plugin: String, key: String, value: String) in
			try within(vault) { try $0.setPluginSetting(plugin: plugin, key: key, value: value) }
		}.runOnQueue(work)

		AsyncFunction("runPluginCommand") { (vault: String, plugin: String, command: String, payload: String) in
			try within(vault) { try $0.runPluginCommand(plugin: plugin, command: command, payload: payload) }
		}.runOnQueue(work)

		AsyncFunction("showPluginView") { (vault: String, plugin: String, shown: String, view: String) in
			try within(vault) { try $0.showPluginView(plugin: plugin, shown: shown, view: view) }
		}.runOnQueue(work)

		AsyncFunction("actInPluginView") { (vault: String, plugin: String, shown: String, action: String, payload: String) in
			try within(vault) { try $0.actInPluginView(plugin: plugin, shown: shown, action: action, payload: payload) }
		}.runOnQueue(work)

		AsyncFunction("hidePluginView") { (vault: String, plugin: String, shown: String) in
			try within(vault) { try $0.hidePluginView(plugin: plugin, shown: shown) }
		}.runOnQueue(work)

		AsyncFunction("answerPlugin") { (vault: String, id: UInt32, answer: String, error: String?) in
			try within(vault) { try $0.answerPlugin(id: id, answer: answer, error: error) }
		}.runOnQueue(work)

		AsyncFunction("savePlugins") { (vault: String) in
			try within(vault) { $0.savePlugins() }
		}.runOnQueue(work)
	}

	private func on<T>(_ address: String, _ ask: (Server) throws -> T) throws -> T {
		try core { try ask(servers.at(address)) }
	}

	private func within<T>(_ location: String, _ ask: (OpenVault) throws -> T) throws -> T {
		try core { try ask(openVaults.at(location)) }
	}
}

/// JavaScript gets the problem as the code of the error.
private func core<T>(_ call: () throws -> T) throws -> T {
	do {
		return try call()
	} catch CoreError.Failed(let problem, let reason) {
		throw Exception(name: "CoreError", description: reason, code: "\(problem)")
	}
}

private enum InvitedRole: String, Enumerable {
	case admin, editor, viewer, guest

	var inCore: InviteRole {
		switch self {
		case .admin: .admin
		case .editor: .editor
		case .viewer: .viewer
		case .guest: .guest
		}
	}
}

private enum OfferedKind: String, Enumerable {
	case note, database

	var inCore: TemplateKind {
		switch self {
		case .note: .note
		case .database: .database
		}
	}
}

private enum OfferedAudience: String, Enumerable {
	case team, link, market

	var inCore: TemplateAudience {
		switch self {
		case .team: .team
		case .link: .link
		case .market: .market
		}
	}
}

private struct TemplateToShare: Record {
	@Field var kind: OfferedKind = .note
	@Field var audience: OfferedAudience = .team
	@Field var groupId: String?
	@Field var name: String = ""
	@Field var description: String = ""
	@Field var includesSamples: Bool = false
	@Field var content: String = ""

	var inCore: NewTemplate {
		NewTemplate(
			kind: kind.inCore,
			audience: audience.inCore,
			groupId: groupId,
			name: name,
			description: description,
			includesSamples: includesSamples,
			content: content
		)
	}
}

private enum KeptReason: String, Enumerable {
	case edit, external, restore

	var inCore: ChangeReason {
		switch self {
		case .edit: .edit
		case .external: .external
		case .restore: .restore
		}
	}
}

private enum Write: String, Enumerable {
	case created, duplicated, saved

	var inCore: NoteWrite {
		switch self {
		case .created: .created
		case .duplicated: .duplicated
		case .saved: .saved
		}
	}
}

private enum MarketplaceKind: String, Enumerable {
	case plugin, theme

	var inCore: ItemKind {
		switch self {
		case .plugin: .plugin
		case .theme: .theme
		}
	}
}

private enum MarketplaceOrder: String, Enumerable {
	case downloads, recent, name

	var inCore: ItemOrder {
		switch self {
		case .downloads: .downloads
		case .recent: .recent
		case .name: .name
		}
	}
}

private enum DecidedSide: String, Enumerable {
	case local, remote, text

	func inCore(_ text: String?) -> KeptSide {
		switch self {
		case .local: .local
		case .remote: .remote
		case .text: .text(text: text ?? "")
		}
	}
}

extension BlockedItem {
	fileprivate var fields: [String: Any?] {
		["id": id, "reason": reason, "versions": versions]
	}
}

extension ItemGroup {
	fileprivate var fields: [String: Any?] {
		["kind": "\(kind)", "items": items.map(\.fields)]
	}
}

extension MarketplaceItem {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"name": name,
			"author": author,
			"description": description,
			"listing": listing?.fields,
			"installed": installed?.fields,
			"update": update,
			"canInstall": canInstall,
			"refusal": refusal,
			"takenBack": takenBack.map { ["versions": $0.versions, "reason": $0.reason] as [String: Any] },
		]
	}
}

extension InstalledItem {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"name": name,
			"author": author,
			"description": description,
			"version": version,
			"theme": theme,
		]
	}
}

extension ItemListing {
	fileprivate var fields: [String: Any?] {
		[
			"version": version,
			"source": source,
			"requires": requires,
			"isSupported": isSupported,
			"permissions": permissions,
			"published": published,
			"downloads": downloads,
			"isAvailable": isAvailable,
		]
	}
}

/// Rust calls it from its own threads.
private final class SyncEvents: SyncListener, @unchecked Sendable {
	private let send: (String) -> Void

	init(_ send: @escaping (String) -> Void) {
		self.send = send
	}

	func tell(event: String) {
		send(event)
	}
}

/// Rust calls it from its own threads.
private final class PluginEvents: PluginListener, @unchecked Sendable {
	private let send: (String) -> Void

	init(_ send: @escaping (String) -> Void) {
		self.send = send
	}

	func tell(event: String) {
		send(event)
	}
}

extension ConflictTexts {
	fileprivate var fields: [String: Any] {
		["local": local, "remote": remote]
	}
}

extension SyncedVersion {
	fileprivate var fields: [String: Any?] {
		[
			"version": version,
			"authorName": authorName,
			"isAuthorDeleted": isAuthorDeleted,
			"deviceId": deviceId,
			"deviceName": deviceName,
			"createdAt": createdAt,
		]
	}
}

extension DeletedFile {
	fileprivate var fields: [String: Any?] {
		["path": path, "version": version, "deletedAt": deletedAt]
	}
}

extension FileOrigin {
	fileprivate var fields: [String: Any?] {
		[
			"createdAt": createdAt,
			"createdBy": createdBy,
			"editedAt": editedAt,
			"editedBy": editedBy,
			"deviceId": deviceId,
		]
	}
}

extension VaultIdentity {
	fileprivate var fields: [String: Any?] {
		["id": id, "name": name]
	}
}

extension VaultEntry {
	fileprivate var fields: [String: Any?] {
		[
			"path": path,
			"diskPath": diskPath,
			"isFolder": isFolder,
			"size": size,
			"modified": modified,
			"created": created,
		]
	}
}

extension TextFile {
	fileprivate var fields: [String: Any] {
		[
			"text": text,
			"revision": revision,
			"size": size,
			"modified": modified,
			"created": created,
		]
	}
}

extension KeptVersion {
	fileprivate var fields: [String: Any] {
		["id": id, "saved": saved, "reason": "\(reason)", "size": size, "hash": hash]
	}
}

private func typedStart(_ kind: String, _ query: String) -> TypedStart {
	switch kind {
	case "link": .link(target: query)
	case "tag": .tag(query: query)
	default: .command(query: query)
	}
}

extension NoteSuggestion {
	fileprivate var fields: [String: Any?] {
		var fields: [String: Any?] = [
			"parts": parts.map(\.fields), "detail": detail, "icon": icon, "text": nil, "command": nil,
		]
		switch choice {
		case .text(let text): fields["text"] = text
		case .command(let command): fields["command"] = command
		}
		return fields
	}
}

extension PassagePart {
	fileprivate var fields: [String: Any] { ["text": text, "isMatch": isMatch] }
}

extension FoundNote {
	fileprivate var fields: [String: Any] {
		[
			"path": path,
			"title": title,
			"folder": folder,
			"matches": matches,
			"passages": passages.map { passage in
				[
					"line": passage.line,
					"parts": passage.parts.map(\.fields),
				] as [String: Any]
			},
		]
	}
}

extension VaultTag {
	fileprivate var fields: [String: Any] {
		["tag": tag, "notes": notes, "notesWithin": notesWithin]
	}
}

extension TaggedNote {
	fileprivate var fields: [String: Any] {
		["path": path, "tags": tags]
	}
}

extension Backlink {
	fileprivate var fields: [String: Any] {
		["path": path, "title": title, "passage": passage]
	}
}

extension LinkEnd {
	fileprivate var fields: [String: Any?] {
		["path": path, "isMissing": isMissing, "line": line]
	}
}

extension PropertyUse {
	fileprivate var fields: [String: Any] {
		["notes": notes, "values": values]
	}
}

extension NoteSummary {
	fileprivate var fields: [String: Any] {
		[
			"path": path,
			"title": title,
			"folder": folder,
			"modified": modified,
			"firstLine": firstLine,
		]
	}
}

extension ThemeManifest {
	fileprivate var fields: [String: Any] {
		[
			"id": id,
			"name": name,
			"displayName": displayName,
			"version": version,
			"light": light,
			"dark": dark,
		]
	}
}

extension Account {
	fileprivate var fields: [String: Any?] {
		["userId": userId, "email": email, "displayName": displayName, "hasKeys": hasKeys]
	}
}

extension ServerVault {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"name": name,
			"role": role,
			"protection": "\(protection)",
			"access": "\(access)",
			"teamId": teamId,
			"memberCount": memberCount,
			"noteCount": noteCount,
		]
	}
}

extension AccountDevice {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"name": name,
			"lastSeenAt": lastSeenAt,
			"isRevoked": isRevoked,
			"isThisOne": isThisOne,
		]
	}
}

extension InvitePreview {
	fileprivate var fields: [String: Any?] {
		[
			"vaultName": vaultName,
			"inviterName": inviterName,
			"role": role,
		]
	}
}

extension VaultPeople {
	fileprivate var fields: [String: Any?] {
		[
			"members": members.map(\.fields),
			"groups": groups.map(\.fields),
			"invites": invites.map(\.fields),
			"presence": presence.map(\.fields),
		]
	}
}

extension VaultMember {
	fileprivate var fields: [String: Any?] {
		[
			"userId": userId,
			"email": email,
			"displayName": displayName,
			"avatarUrl": avatarUrl,
			"role": role,
			"joinedAt": joinedAt,
		]
	}
}

extension MemberGroup {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"name": name,
			"memberIds": memberIds,
		]
	}
}

extension PendingInvite {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"email": email,
			"role": role,
			"expiresAt": expiresAt,
		]
	}
}

extension NotePresence {
	fileprivate var fields: [String: Any?] {
		[
			"userId": userId,
			"path": path,
			"canWrite": canWrite,
		]
	}
}

extension PublicNote {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"path": path,
			"link": link,
		]
	}
}

extension SharedTemplate {
	fileprivate var fields: [String: Any?] {
		[
			"id": id,
			"kind": "\(kind)",
			"audience": "\(audience)",
			"groupId": groupId,
			"groupName": groupName,
			"ownerName": ownerName,
			"name": name,
			"description": description,
			"version": version,
			"link": link,
			"updatedAt": updatedAt,
		]
	}
}

extension PublicTemplate {
	fileprivate var fields: [String: Any?] {
		[
			"slug": slug,
			"kind": "\(kind)",
			"name": name,
			"description": description,
			"ownerName": ownerName,
			"version": version,
			"fileCount": fileCount,
			"updatedAt": updatedAt,
		]
	}
}

extension OpenedTemplate {
	fileprivate var fields: [String: Any?] {
		[
			"template": template.fields,
			"content": content,
		]
	}
}
