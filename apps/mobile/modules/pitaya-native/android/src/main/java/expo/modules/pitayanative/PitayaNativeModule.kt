package expo.modules.pitayanative

import android.content.Intent
import android.net.Uri
import android.os.Build
<<<<<<< HEAD
import android.view.ViewGroup
import android.widget.Toast
=======
>>>>>>> origin/main
import androidx.core.view.WindowCompat
import com.tom_roush.pdfbox.android.PDFBoxResourceLoader
import com.tom_roush.pdfbox.pdmodel.PDDocument
import com.tom_roush.pdfbox.text.PDFTextStripper
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.functions.Queues
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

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

<<<<<<< HEAD
    AsyncFunction("keepFocusOut") { nativeId: String ->
      val root = appContext.currentActivity?.window?.decorView ?: return@AsyncFunction
      val frame = ReactFindViewUtil.findView(root, nativeId) as? ViewGroup ?: return@AsyncFunction
      frame.descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
      frame.findFocus()?.clearFocus()
    }.runOnQueue(Queues.MAIN)

    AsyncFunction("sharedItems") {
      appContext.reactContext?.let(SharedItems::read) ?: "[]"
    }

    AsyncFunction("forgetSharedItem") { id: String ->
      appContext.reactContext?.let { SharedItems.forget(it, id) }
    }

    AsyncFunction("leaveToOtherApp") { message: String ->
      val activity = appContext.currentActivity ?: return@AsyncFunction
      Toast.makeText(activity.applicationContext, message, Toast.LENGTH_SHORT).show()
      activity.moveTaskToBack(true)
    }.runOnQueue(Queues.MAIN)

=======
>>>>>>> origin/main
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
