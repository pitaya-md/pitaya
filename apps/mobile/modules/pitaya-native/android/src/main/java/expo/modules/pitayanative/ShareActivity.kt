package expo.modules.pitayanative

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ProgressBar
import android.widget.Toast
import java.io.IOException
import kotlin.concurrent.thread

/** Takes what another app shares, without a look of its own, and then opens the app. */
class ShareActivity : Activity() {
  @Volatile private var isCancelled = false

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    val spinner = ProgressBar(this).apply { visibility = View.INVISIBLE }
    val center = FrameLayout.LayoutParams(
      FrameLayout.LayoutParams.WRAP_CONTENT,
      FrameLayout.LayoutParams.WRAP_CONTENT,
      Gravity.CENTER,
    )
    setContentView(FrameLayout(this).apply { addView(spinner, center) })
    spinner.postDelayed({ spinner.visibility = View.VISIBLE }, SPINNER_DELAY)
    thread(name = "pitaya-share") {
      val problem = take()
      runOnUiThread { if (!isCancelled) finish(problem) }
    }
  }

  override fun onDestroy() {
    isCancelled = true
    super.onDestroy()
  }

  /** Whatever the other app sent, this one must not crash in front of it. */
  private fun take(): String? = try {
    SharedItems.take(applicationContext, intent) { isCancelled }
    null
  } catch (error: ShareRefused) {
    error.message
  } catch (error: IOException) {
    Log.w(TAG, "a shared item was not saved", error)
    "Pitaya could not save this. Check the free space on this phone."
  } catch (error: RuntimeException) {
    Log.w(TAG, "a shared item was not read", error)
    "Pitaya cannot read what this app shared."
  }

  private fun finish(problem: String?) {
    if (problem == null) {
      val open = Intent(Intent.ACTION_VIEW, Uri.parse(LINK)).setPackage(packageName)
      startActivity(open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } else {
      Toast.makeText(applicationContext, problem, Toast.LENGTH_LONG).show()
    }
    finish()
  }

  private companion object {
    const val LINK = "pitaya://save-shared"
    const val SPINNER_DELAY = 400L
    const val TAG = "PitayaShare"
  }
}
