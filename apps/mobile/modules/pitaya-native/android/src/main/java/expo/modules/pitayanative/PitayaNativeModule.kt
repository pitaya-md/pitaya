package expo.modules.pitayanative

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.view.inputmethod.InputMethodManager
import android.webkit.WebView
import androidx.core.view.WindowCompat
import com.facebook.react.uimanager.util.ReactFindViewUtil
import com.tom_roush.pdfbox.android.PDFBoxResourceLoader
import com.tom_roush.pdfbox.pdmodel.PDDocument
import com.tom_roush.pdfbox.text.PDFTextStripper
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.functions.Queues
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

private fun findWebView(view: View): WebView? = when (view) {
  is WebView -> view
  is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { findWebView(view.getChildAt(it)) }
  else -> null
}

private fun hideKeyboard(view: View) {
  view.context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(view.windowToken, 0)
}

private fun writeIn(webView: WebView) {
  webView.requestFocus()
  webView.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(webView, 0)
}

/** A menu or a dialog that is still closing holds the focus of the window, so this waits for it. */
private fun writeWhenWindowHasFocus(webView: WebView) {
  if (webView.hasWindowFocus()) return writeIn(webView)
  val observer = webView.viewTreeObserver
  observer.addOnWindowFocusChangeListener(object : ViewTreeObserver.OnWindowFocusChangeListener {
    override fun onWindowFocusChanged(hasFocus: Boolean) {
      if (!hasFocus) return
      webView.viewTreeObserver.removeOnWindowFocusChangeListener(this)
      webView.post { if (webView.isShown) writeIn(webView) }
    }
  })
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

    AsyncFunction("setWebViewFocus") { nativeId: String, focus: String ->
      val root = appContext.currentActivity?.window?.decorView ?: return@AsyncFunction
      val frame = ReactFindViewUtil.findView(root, nativeId) as? ViewGroup ?: return@AsyncFunction
      if (focus == "blocked") {
        val focused = frame.findFocus()
        frame.descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
        focused?.let {
          hideKeyboard(it)
          it.clearFocus()
        }
        return@AsyncFunction
      }
      frame.descendantFocusability = ViewGroup.FOCUS_AFTER_DESCENDANTS
      if (focus == "taken") findWebView(frame)?.let(::writeWhenWindowHasFocus)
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
