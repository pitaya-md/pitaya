package expo.modules.pitayanative

import android.content.Intent
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.core.view.WindowCompat
import com.tom_roush.pdfbox.android.PDFBoxResourceLoader
import com.tom_roush.pdfbox.pdmodel.PDDocument
import com.tom_roush.pdfbox.text.PDFTextStripper
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.functions.Queues
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

private fun shownWebViews(view: View): List<WebView> = when {
  !view.isShown -> emptyList()
  view is WebView -> listOf(view)
  view is ViewGroup -> (0 until view.childCount).flatMap { shownWebViews(view.getChildAt(it)) }
  else -> emptyList()
}

private fun visibleArea(view: View): Int {
  val area = Rect()
  return if (view.getGlobalVisibleRect(area)) area.width() * area.height() else 0
}

class PitayaNativeModule : Module() {
  override fun definition() = ModuleDefinition {
    Name("PitayaNative")

    Function("createBookmark") { _: String -> null as String? }

    Function("resolveBookmark") { _: String -> null as Map<String, Any>? }

    Function("takePersistablePermission") { uri: String ->
      val context = appContext.reactContext ?: return@Function false
      val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
      try {
        context.contentResolver.takePersistableUriPermission(Uri.parse(uri), flags)
        true
      } catch (error: SecurityException) {
        false
      }
    }

    AsyncFunction("setNavigationBarDark") { dark: Boolean ->
      val window = appContext.currentActivity?.window ?: return@AsyncFunction
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) window.isNavigationBarContrastEnforced = false
      WindowCompat.getInsetsController(window, window.decorView).isAppearanceLightNavigationBars = !dark
    }.runOnQueue(Queues.MAIN)

    AsyncFunction("focusWebView") {
      appContext.currentActivity?.window?.decorView?.let(::shownWebViews)?.maxByOrNull(::visibleArea)?.requestFocus()
      Unit
    }.runOnQueue(Queues.MAIN)

    Function("aes256GcmSeal") { key: ByteArray, nonce: ByteArray, plaintext: ByteArray ->
      PitayaCrypto.aesGcmSeal(key, nonce, plaintext)
    }

    Function("aes256GcmOpen") { key: ByteArray, nonce: ByteArray, ciphertext: ByteArray, tag: ByteArray ->
      PitayaCrypto.aesGcmOpen(key, nonce, ciphertext, tag)
    }

    Function("hkdfSha256") { ikm: ByteArray, salt: ByteArray, info: String, length: Int ->
      PitayaCrypto.hkdfSha256(ikm, salt, info, length)
    }

    Function("x25519PublicKey") { privateKey: ByteArray ->
      PitayaCrypto.x25519PublicKey(privateKey)
    }

    Function("x25519SharedSecret") { privateKey: ByteArray, publicKey: ByteArray ->
      PitayaCrypto.x25519SharedSecret(privateKey, publicKey)
    }

    Function("sha256") { data: ByteArray ->
      PitayaCrypto.sha256(data)
    }

    AsyncFunction("argon2id") { password: String, salt: ByteArray, memoryCost: Int, timeCost: Int, parallelism: Int, hashLength: Int ->
      PitayaCrypto.argon2id(password, salt, memoryCost, timeCost, parallelism, hashLength)
    }

    AsyncFunction("extractPdfText") { uri: String ->
      val context = appContext.reactContext
        ?: throw CodedException("ERR_NO_CONTEXT", "The app is not ready to read PDFs.", null)
      PDFBoxResourceLoader.init(context)
      val stream = context.contentResolver.openInputStream(Uri.parse(uri))
        ?: throw CodedException("ERR_UNREADABLE_PDF", "The PDF could not be opened.", null)
      stream.use { input ->
        PDDocument.load(input).use { document ->
          val stripper = PDFTextStripper()
          (1..document.numberOfPages).map { page ->
            stripper.startPage = page
            stripper.endPage = page
            stripper.getText(document)
          }
        }
      }
    }
  }
}
