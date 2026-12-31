package app.pitaya.core

import android.content.Context

/** Lets the core ask Android whether it trusts the certificate of a server. */
object Certificates {
  init {
    System.loadLibrary("mobile_core")
  }

  @JvmStatic external fun prepare(context: Context)
}
