package app.pitaya.core

import app.pitaya.core.rust.OpenVault

/**
 * Every vault that the app has used, because a vault can be open only once. `state` is where the app
 * keeps what the person may change in them.
 */
class OpenVaults(private val state: String) {
  private val known = mutableMapOf<String, OpenVault>()

  @Synchronized
  fun at(location: String): OpenVault {
    known[location]?.let {
      if (it.isPresent()) return it
      known.remove(location)
      it.destroy()
    }
    return OpenVault(location).also {
      it.followKnownAccess(state)
      known[location] = it
    }
  }
}
