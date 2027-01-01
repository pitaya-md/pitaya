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

private const val KEYBOARD_TRIES = 20
private const val KEYBOARD_TRY_DELAY_MS = 100L

private fun writeIn(webView: WebView) {
  webView.requestFocus()
  showKeyboard(webView, KEYBOARD_TRIES)
}

/** Android refuses the keyboard until it has connected it to the view that just took the focus. */
private fun showKeyboard(webView: WebView, tries: Int) {
  val keyboard = webView.context.getSystemService(InputMethodManager::class.java) ?: return
  if (keyboard.showSoftInput(webView, 0) || tries <= 1) return
  webView.postDelayed({
    if (webView.hasFocus() && webView.hasWindowFocus()) showKeyboard(webView, tries - 1)
  }, KEYBOARD_TRY_DELAY_MS)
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

    Function("folderPath") { uri: String ->
      appContext.reactContext?.let { DeviceFolders.path(it, Uri.parse(uri)) }
    }

    Function("hasFolderAccess") {
      appContext.reactContext?.let(DeviceFolders::isAllowed) ?: false
    }

    AsyncFunction("openFolderAccessSettings") {
      appContext.currentActivity?.let(DeviceFolders::openSettings)
    }.runOnQueue(Queues.MAIN)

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
