package app.pitaya.core

import app.pitaya.core.rust.OpenVault

/** Every vault that the app has used, because a vault can be open only once. */
class OpenVaults {
  private val known = mutableMapOf<String, OpenVault>()

  @Synchronized
  fun at(location: String): OpenVault {
    known[location]?.let {
      if (it.isPresent()) return it
      known.remove(location)
      it.destroy()
    }
    return OpenVault(location).also { known[location] = it }
  }
}
