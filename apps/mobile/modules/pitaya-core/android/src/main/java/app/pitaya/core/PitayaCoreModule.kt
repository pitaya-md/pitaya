package app.pitaya.core

import app.pitaya.core.rust.Account
import app.pitaya.core.rust.CoreException
import app.pitaya.core.rust.InviteRole
import app.pitaya.core.rust.NoteSummary
import app.pitaya.core.rust.Protection
import app.pitaya.core.rust.Server
import app.pitaya.core.rust.ServerVault
import app.pitaya.core.rust.ThemeManifest
import app.pitaya.core.rust.builtinThemes
import app.pitaya.core.rust.communityThemes
import app.pitaya.core.rust.readThemeManifest
import app.pitaya.core.rust.recentNotes
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.exception.Exceptions
import expo.modules.kotlin.functions.Coroutine
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class PitayaCoreModule : Module() {
  private val servers by lazy {
    Servers(appContext.reactContext?.applicationContext ?: throw Exceptions.ReactContextLost())
  }

  override fun definition() = ModuleDefinition {
    Name("PitayaCore")

    AsyncFunction("recentNotes") Coroutine { vault: String, limit: Int ->
      core { recentNotes(vault, limit.toUInt()).map { it.fields() } }
    }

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

    AsyncFunction("deviceId") Coroutine { server: String ->
      on(server) { it.deviceId() }
    }

    AsyncFunction("accessToken") Coroutine { server: String, refused: String? ->
      on(server) { it.accessToken(refused) }
    }

    AsyncFunction("vaultKey") Coroutine { server: String, id: String ->
      on(server) { it.vaultKey(id) }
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
  }

  private suspend fun <T> on(address: String, ask: (Server) -> T): T =
    core { ask(servers.at(address)) }
}

/** JavaScript gets the problem as the code of the error. */
private suspend fun <T> core(call: () -> T): T = withContext(Dispatchers.IO) {
  try {
    call()
  } catch (error: CoreException.Failed) {
    throw CodedException(error.problem.inScript(), error.reason, error)
  }
}

/** `KEYS_LOCKED` as `keysLocked`. */
private fun Enum<*>.inScript(): String =
  name.lowercase().replace(Regex("_(.)")) { it.groupValues[1].uppercase() }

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
