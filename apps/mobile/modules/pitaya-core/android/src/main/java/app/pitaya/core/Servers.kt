package app.pitaya.core

import android.content.Context
import android.os.Build
import app.pitaya.core.rust.Server

/** One [Server] for each address, because each renews its session alone. */
class Servers(private val context: Context) {
  private val known = mutableMapOf<String, Server>()
  private val keychain by lazy {
    Certificates.prepare(context)
    Keychain(context)
  }

  @Synchronized
  fun at(address: String): Server = known.getOrPut(address) {
    val server = Server(address, Build.MODEL, "android", keychain)
    // Two spellings of one address share the server.
    known.getOrPut(server.address()) { server }
  }
}
