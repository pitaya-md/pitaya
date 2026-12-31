import ExpoModulesCore
import Foundation

public final class PitayaCoreModule: Module {
	private let servers = Servers()
	/// The default queue of Expo runs one call at a time for all modules, and these wait for a server.
	private let work = DispatchQueue(
		label: "app.pitaya.core", qos: .userInitiated, attributes: .concurrent)

	public func definition() -> ModuleDefinition {
		Name("PitayaCore")

		AsyncFunction("recentNotes") { (vault: String, limit: UInt32) in
			try core { try recentNotes(vault: vault, limit: limit).map(\.fields) }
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

		AsyncFunction("deviceId") { (server: String) in
			try self.on(server) { try $0.deviceId() }
		}.runOnQueue(work)

		AsyncFunction("accessToken") { (server: String, refused: String?) in
			try self.on(server) { try $0.accessToken(refused: refused) }
		}.runOnQueue(work)

		AsyncFunction("vaultKey") { (server: String, id: String) in
			try self.on(server) { try $0.vaultKey(id: id) }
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
	}

	private func on<T>(_ address: String, _ ask: (Server) throws -> T) throws -> T {
		try core { try ask(servers.at(address)) }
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
